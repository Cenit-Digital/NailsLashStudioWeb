//! La caché corta de la ocupación (port de `api/src/cache.test.ts`).

use std::future::{Ready, ready};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use app::cache::CacheCorta;
use app::servicios::ErrorServicio;
use dominio::tiempo::iso_utc;
use futures_util::FutureExt as _;
use jiff::Timestamp;

/// 2026-11-01T10:00:00.000Z
const T0_S: i64 = 1_793_527_200;

fn en(milisegundos: i64) -> Timestamp {
    let nanos = i32::try_from(milisegundos.rem_euclid(1000) * 1_000_000).unwrap_or_default();
    Timestamp::constant(T0_S + milisegundos.div_euclid(1000), nanos)
}

type Resultado = Result<String, ErrorServicio>;

/// El cálculo de los tests: «valor N de <hora>», contando las llamadas.
fn calcular(llamadas: &Arc<AtomicUsize>) -> impl FnOnce(Timestamp) -> Ready<Resultado> + use<> {
    let llamadas = Arc::clone(llamadas);
    move |ahora| {
        let n = llamadas.fetch_add(1, Ordering::SeqCst) + 1;
        ready(Ok(format!("valor {n} de {}", iso_utc(ahora))))
    }
}

fn montar() -> (CacheCorta<String>, Arc<AtomicUsize>) {
    (CacheCorta::new(60_000), Arc::new(AtomicUsize::new(0)))
}

#[laravel::test]
async fn la_primera_vez_calcula_con_la_hora_pedida() {
    let (cache, llamadas) = montar();
    assert_eq!(
        cache.obtener(en(0), calcular(&llamadas)).await.unwrap(),
        "valor 1 de 2026-11-01T10:00:00.000Z"
    );
    assert_eq!(llamadas.load(Ordering::SeqCst), 1);
}

#[laravel::test]
async fn dentro_de_los_60_s_devuelve_lo_guardado_sin_volver_a_calcular() {
    let (cache, llamadas) = montar();
    cache.obtener(en(0), calcular(&llamadas)).await.unwrap();
    assert_eq!(
        cache.obtener(en(59_999), calcular(&llamadas)).await.unwrap(),
        "valor 1 de 2026-11-01T10:00:00.000Z"
    );
    assert_eq!(llamadas.load(Ordering::SeqCst), 1);
}

#[laravel::test]
async fn a_los_60_s_justos_vuelve_a_calcular() {
    let (cache, llamadas) = montar();
    cache.obtener(en(0), calcular(&llamadas)).await.unwrap();
    assert_eq!(
        cache.obtener(en(60_000), calcular(&llamadas)).await.unwrap(),
        "valor 2 de 2026-11-01T10:01:00.000Z"
    );
    assert_eq!(llamadas.load(Ordering::SeqCst), 2);
}

#[laravel::test]
async fn el_nuevo_calculo_empieza_otra_ventana_de_60_s() {
    let (cache, llamadas) = montar();
    cache.obtener(en(0), calcular(&llamadas)).await.unwrap();
    cache.obtener(en(60_000), calcular(&llamadas)).await.unwrap();
    assert_eq!(
        cache.obtener(en(119_999), calcular(&llamadas)).await.unwrap(),
        "valor 2 de 2026-11-01T10:01:00.000Z"
    );
    assert_eq!(llamadas.load(Ordering::SeqCst), 2);
}

#[laravel::test]
async fn si_el_reloj_va_hacia_atras_no_se_fia_de_lo_guardado() {
    let (cache, llamadas) = montar();
    cache.obtener(en(0), calcular(&llamadas)).await.unwrap();
    assert_eq!(
        cache.obtener(en(-1), calcular(&llamadas)).await.unwrap(),
        "valor 2 de 2026-11-01T09:59:59.999Z"
    );
    assert_eq!(llamadas.load(Ordering::SeqCst), 2);
}

#[laravel::test]
async fn dos_peticiones_a_la_vez_comparten_un_solo_calculo() {
    let (cache, llamadas) = montar();
    let lento = |n: Arc<AtomicUsize>| {
        move |ahora: Timestamp| async move {
            let llamada = n.fetch_add(1, Ordering::SeqCst) + 1;
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            Ok(format!("valor {llamada} de {}", iso_utc(ahora)))
        }
    };
    let (a, b) = tokio::join!(
        cache.obtener(en(0), lento(Arc::clone(&llamadas))),
        cache.obtener(en(10), lento(Arc::clone(&llamadas)))
    );
    assert_eq!(a.as_deref(), Ok("valor 1 de 2026-11-01T10:00:00.000Z"));
    assert_eq!(b, a);
    assert_eq!(llamadas.load(Ordering::SeqCst), 1);
}

#[laravel::test]
async fn un_fallo_no_se_guarda_la_siguiente_peticion_vuelve_a_calcular() {
    let (cache, llamadas) = montar();
    let falla = {
        let n = Arc::clone(&llamadas);
        move |_| {
            n.fetch_add(1, Ordering::SeqCst);
            ready(Err(ErrorServicio("Google caído".into())))
        }
    };
    assert_eq!(
        cache.obtener(en(0), falla).await,
        Err(ErrorServicio("Google caído".into()))
    );
    let bien = {
        let n = Arc::clone(&llamadas);
        move |_| {
            n.fetch_add(1, Ordering::SeqCst);
            ready(Ok("bien".to_owned()))
        }
    };
    assert_eq!(cache.obtener(en(1), bien).await.as_deref(), Ok("bien"));
    assert_eq!(llamadas.load(Ordering::SeqCst), 2);
}

#[laravel::test]
async fn un_fallo_antiguo_no_borra_un_calculo_posterior() {
    let (cache, llamadas) = montar();
    let (fallar, senal) = tokio::sync::oneshot::channel::<()>();
    let pendiente = {
        let n = Arc::clone(&llamadas);
        move |_| {
            n.fetch_add(1, Ordering::SeqCst);
            async move {
                let _ = senal.await;
                Err::<String, _>(ErrorServicio("tarde".into()))
            }
        }
    };
    let mut primero = Box::pin(cache.obtener(en(0), pendiente));
    // Un primer sondeo guarda el cálculo en curso, como la llamada síncrona de `obtener` en TypeScript.
    assert!((&mut primero).now_or_never().is_none());
    cache.invalidar();
    let segundo = {
        let n = Arc::clone(&llamadas);
        move |_| {
            n.fetch_add(1, Ordering::SeqCst);
            ready(Ok("segundo".to_owned()))
        }
    };
    assert_eq!(cache.obtener(en(1), segundo).await.as_deref(), Ok("segundo"));
    fallar.send(()).unwrap();
    assert_eq!(primero.await, Err(ErrorServicio("tarde".into())));
    assert_eq!(
        cache.obtener(en(2), calcular(&llamadas)).await.as_deref(),
        Ok("segundo")
    );
    assert_eq!(llamadas.load(Ordering::SeqCst), 2);
}

#[laravel::test]
async fn invalidar_obliga_a_calcular_de_nuevo_aunque_no_hayan_pasado_60_s() {
    let (cache, llamadas) = montar();
    cache.obtener(en(0), calcular(&llamadas)).await.unwrap();
    cache.invalidar();
    assert_eq!(
        cache.obtener(en(1), calcular(&llamadas)).await.unwrap(),
        "valor 2 de 2026-11-01T10:00:00.001Z"
    );
    assert_eq!(llamadas.load(Ordering::SeqCst), 2);
}
