//! @s23 con un PostgreSQL REAL (port de `api/src/candado-pg.integracion.test.ts`). En la CI, el servicio `postgres`
//! del job (fijado por digest) y `cargo test -- --ignored` con `DATABASE_URL`; sin esa variable no se ejecutan.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use app::reservar::{Dependencias, reservar};
use app::servicios::candado_pg::CandadoPg;
use app::servicios::{Avisos, Candado, ErrorServicio, Google, Turnstile};
use app::testing::{AvisosEnMemoria, GoogleEnMemoria, TurnstileDoble, ajustes};
use dominio::reserva::{Preparada, Resultado};
use dominio::validacion::validar_reserva;
use jiff::Timestamp;
use serde_json::json;
use tokio::sync::oneshot;

const MOTIVO: &str = "necesita PostgreSQL: DATABASE_URL (la CI lo corre con --ignored)";

fn candado() -> CandadoPg {
    let url = std::env::var("DATABASE_URL").unwrap_or_else(|_| panic!("{MOTIVO}"));
    CandadoPg::new(url, 2)
}

#[derive(Default)]
struct Traza(Mutex<Vec<&'static str>>);

impl Traza {
    fn apuntar(&self, paso: &'static str) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(paso);
    }

    fn pasos(&self) -> Vec<&'static str> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// Cualquier resultado: al candado solo le importa que el trabajo acabe.
const HECHO: Resultado = Resultado::HoraOcupada;

#[laravel::test]
#[ignore = "necesita PostgreSQL: DATABASE_URL (la CI lo corre con --ignored)"]
async fn dos_trabajos_del_mismo_dia_se_ejecutan_de_uno_en_uno() {
    let candado = candado();
    let traza = Traza::default();
    let (a_dentro, a_ha_entrado) = oneshot::channel::<()>();

    // `b` se lanza cuando `a` ya TIENE el bloqueo; `a` lo retiene 150 ms más.
    let (a, b) = tokio::join!(
        candado.con_dia(
            "2026-11-03",
            Box::pin(async {
                traza.apuntar("a:entra");
                let _ = a_dentro.send(());
                tokio::time::sleep(Duration::from_millis(150)).await;
                traza.apuntar("a:sale");
                Ok(HECHO)
            })
        ),
        async {
            let _ = a_ha_entrado.await;
            candado
                .con_dia(
                    "2026-11-03",
                    Box::pin(async {
                        traza.apuntar("b:entra");
                        traza.apuntar("b:sale");
                        Ok(HECHO)
                    }),
                )
                .await
        }
    );
    assert!(a.is_ok() && b.is_ok());
    assert_eq!(traza.pasos(), ["a:entra", "a:sale", "b:entra", "b:sale"]);
}

#[laravel::test]
#[ignore = "necesita PostgreSQL: DATABASE_URL (la CI lo corre con --ignored)"]
async fn dias_distintos_no_se_bloquean_entre_si() {
    let candado = candado();
    let traza = Traza::default();
    let (a_dentro, a_ha_entrado) = oneshot::channel::<()>();
    let (b_dentro, b_ha_entrado) = oneshot::channel::<()>();

    // `a` no suelta su día hasta que `b` ha entrado en el suyo: si se bloquearan, no acabaría nunca (y el plazo lo
    // delataría).
    let trabajos = async {
        tokio::join!(
            candado.con_dia(
                "2026-11-03",
                Box::pin(async {
                    traza.apuntar("a:entra");
                    let _ = a_dentro.send(());
                    let _ = b_ha_entrado.await;
                    traza.apuntar("a:sale");
                    Ok(HECHO)
                })
            ),
            async {
                let _ = a_ha_entrado.await;
                candado
                    .con_dia(
                        "2026-11-04",
                        Box::pin(async {
                            traza.apuntar("b:entra");
                            let _ = b_dentro.send(());
                            traza.apuntar("b:sale");
                            Ok(HECHO)
                        }),
                    )
                    .await
            }
        )
    };
    let (a, b) = tokio::time::timeout(Duration::from_secs(15), trabajos).await.unwrap();
    assert!(a.is_ok() && b.is_ok());
    assert_eq!(traza.pasos(), ["a:entra", "b:entra", "b:sale", "a:sale"]);
}

#[laravel::test]
#[ignore = "necesita PostgreSQL: DATABASE_URL (la CI lo corre con --ignored)"]
async fn si_el_trabajo_falla_el_error_sube_y_el_dia_queda_libre() {
    let candado = candado();
    let fallo = candado
        .con_dia(
            "2026-11-05",
            Box::pin(async { Err(ErrorServicio("google caído".into())) }),
        )
        .await;
    assert_eq!(fallo, Err(ErrorServicio("google caído".into())));
    let libre = candado.con_dia("2026-11-05", Box::pin(async { Ok(HECHO) })).await;
    assert_eq!(libre, Ok(HECHO));
}

fn peticion(clave: &str, nombre: &str) -> Preparada {
    let cuerpo = json!({
        "opcion": "manicura-rusa-m",
        "inicio": "2026-11-03T11:00:00.000Z",
        "nombre": nombre,
        "telefono": "611223344",
        "email": "c@mail.es",
        "clave": clave,
        "turnstile": "t",
    });
    match validar_reserva(&cuerpo).map(Preparada::new) {
        Ok(Some(preparada)) => preparada,
        Ok(None) => panic!("inicio sin instante"),
        Err(error) => panic!("{error}"),
    }
}

#[laravel::test]
#[ignore = "necesita PostgreSQL: DATABASE_URL (la CI lo corre con --ignored)"]
async fn s23_una_trabajadora_un_unico_hueco_a_las_12_y_dos_clientas_a_la_vez_una_sola_cita() {
    let google = Arc::new(GoogleEnMemoria::new(&["trabajadora-1"]));
    // Lo demás del día, ocupado: solo queda libre el hueco de 12:00 a 13:00 (Madrid, UTC+1).
    google.ocupar(
        "trabajadora-1",
        &[
            ("2026-11-03T10:00:00+01:00", "2026-11-03T12:00:00+01:00"),
            ("2026-11-03T13:00:00+01:00", "2026-11-03T20:00:00+01:00"),
        ],
    );
    google.espera_ms.store(100, Ordering::SeqCst);
    let deps = Dependencias {
        google: Arc::clone(&google) as Arc<dyn Google>,
        candado: Arc::new(candado()) as Arc<dyn Candado>,
        turnstile: Arc::new(TurnstileDoble::default()) as Arc<dyn Turnstile>,
        avisos: Arc::new(AvisosEnMemoria::default()) as Arc<dyn Avisos>,
        ajustes: Arc::new(ajustes(&["trabajadora-1"])),
    };
    // Viernes 30-oct-2026 a las 11:00 de Madrid.
    let ahora = Timestamp::constant(1_793_354_400, 0);
    let (ana, bea) = (
        peticion("0f8fad5b-d9cb-469f-a165-70867728950e", "Ana"),
        peticion("7c9e6679-7425-40de-944b-e07fc1f90ae7", "Bea"),
    );

    let (a, b) = tokio::join!(reservar(&ana, None, ahora, &deps), reservar(&bea, None, ahora, &deps));
    let mut tipos = [a, b].map(|r| match r {
        Ok(Resultado::Creada(_)) => "creada",
        Ok(Resultado::HoraOcupada) => "hora-ocupada",
        otro => panic!("{otro:?}"),
    });
    tipos.sort_unstable();
    assert_eq!(tipos, ["creada", "hora-ocupada"]);
    assert_eq!(google.eventos().len(), 1);
}

// PGPASSWORD (como node-postgres): en el clúster la URL va en un ConfigMap, sin contraseña, y la contraseña en un Secret.

#[test]
fn una_url_sin_contrasena_toma_la_de_pgpassword() {
    let candado = CandadoPg::new("postgresql://citas_app@pg:5432/citas".to_owned(), 1)
        .con_password(Some("del-secret".to_owned()));
    let config = candado.configuracion().unwrap();
    assert_eq!(config.get_password(), Some(&b"del-secret"[..]));
    assert_eq!(config.get_user(), Some("citas_app"));
}

#[test]
fn la_contrasena_de_la_url_gana_a_pgpassword() {
    let candado = CandadoPg::new("postgresql://u:de-la-url@pg:5432/citas".to_owned(), 1)
        .con_password(Some("del-secret".to_owned()));
    assert_eq!(candado.configuracion().unwrap().get_password(), Some(&b"de-la-url"[..]));
}

#[test]
fn una_contrasena_vacia_en_la_url_cuenta_como_ninguna() {
    let candado =
        CandadoPg::new("postgresql://u:@pg:5432/citas".to_owned(), 1).con_password(Some("del-secret".to_owned()));
    assert_eq!(
        candado.configuracion().unwrap().get_password(),
        Some(&b"del-secret"[..])
    );
}

#[test]
fn el_debug_no_muestra_ni_la_url_ni_la_contrasena() {
    let candado = CandadoPg::new("postgresql://u:de-la-url@pg:5432/citas".to_owned(), 1)
        .con_password(Some("del-secret".to_owned()));
    let texto = format!("{candado:?}");
    assert!(!texto.contains("de-la-url") && !texto.contains("del-secret"), "{texto}");
    assert!(texto.contains("[oculta]"), "{texto}");
}

#[test]
fn sin_pgpassword_ni_contrasena_en_la_url_va_sin_contrasena() {
    for password in [None, Some(String::new())] {
        let candado = CandadoPg::new("postgresql://u@pg:5432/citas".to_owned(), 1).con_password(password);
        assert_eq!(candado.configuracion().unwrap().get_password(), None);
    }
}

#[test]
fn una_url_invalida_es_un_error_de_servicio() {
    let error = CandadoPg::new("postgresql://u@pg:no-es-un-puerto/citas".to_owned(), 1)
        .configuracion()
        .unwrap_err();
    assert!(error.0.starts_with("postgres: "), "{error:?}");
}

#[laravel::test]
#[ignore = "necesita PostgreSQL: DATABASE_URL_SIN_CONTRASENA y PGPASSWORD_CI (la CI lo corre con --ignored)"]
async fn conecta_con_la_url_sin_contrasena_y_pgpassword() {
    let variable = |nombre: &str| std::env::var(nombre).unwrap_or_else(|_| panic!("necesita {nombre}"));
    let candado =
        CandadoPg::new(variable("DATABASE_URL_SIN_CONTRASENA"), 1).con_password(Some(variable("PGPASSWORD_CI")));
    let resultado = candado.con_dia("2026-11-03", Box::pin(async { Ok(HECHO) })).await;
    assert!(resultado.is_ok(), "{resultado:?}");
}

#[laravel::test]
#[ignore = "necesita PostgreSQL: DATABASE_URL_SIN_CONTRASENA (la CI lo corre con --ignored)"]
async fn sin_pgpassword_la_url_sin_contrasena_no_entra_y_el_error_sube() {
    let url =
        std::env::var("DATABASE_URL_SIN_CONTRASENA").unwrap_or_else(|_| panic!("necesita DATABASE_URL_SIN_CONTRASENA"));
    let candado = CandadoPg::new(url, 1);
    let resultado = candado.con_dia("2026-11-03", Box::pin(async { Ok(HECHO) })).await;
    let error = resultado.unwrap_err();
    assert!(error.0.starts_with("postgres: "), "{error:?}");
}
