//! La API HTTP con las utilidades de test del framework (port de `api/src/app.test.ts`): cada test tiene su propia
//! aplicación, con los dobles cambiados en el contenedor (`swap_as`) y el reloj fijado (`travel_to`).

use std::sync::Arc;
use std::sync::atomic::Ordering;

use app::http::ORIGEN;
use app::servicios::{Avisos, Candado, Google, Turnstile};
use app::testing::{
    AvisosEnMemoria, CALENDARIOS, CandadoEnMemoria, ConsultaOcupacion, GoogleEnMemoria, TurnstileDoble,
};
use jiff::Timestamp;
use laravel::http::Method;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

const CLAVE: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

/// Viernes 30-oct-2026 a las 11:00 de Madrid: el reloj del SERVIDOR.
const AHORA: Timestamp = Timestamp::constant(1_793_354_400, 0);

struct Dobles {
    google: Arc<GoogleEnMemoria>,
    turnstile: Arc<TurnstileDoble>,
    avisos: Arc<AvisosEnMemoria>,
}

fn montar(app: &Application) -> Dobles {
    let google = Arc::new(GoogleEnMemoria::new(&CALENDARIOS));
    let turnstile = Arc::new(TurnstileDoble::default());
    let avisos = Arc::new(AvisosEnMemoria::default());
    app.swap_as(Arc::clone(&google) as Arc<dyn Google>)
        .swap_as(Arc::clone(&turnstile) as Arc<dyn Turnstile>)
        .swap_as(Arc::clone(&avisos) as Arc<dyn Avisos>)
        .swap_as(Arc::new(CandadoEnMemoria::default()) as Arc<dyn Candado>)
        .travel_to(AHORA);
    Dobles {
        google,
        turnstile,
        avisos,
    }
}

fn cuerpo(cambios: Value) -> Value {
    let mut cuerpo = json!({
        "opcion": "manicura-rusa-m",
        "inicio": "2026-11-03T09:00:00.000Z",
        "nombre": "Ana",
        "telefono": "611 22 33 44",
        "email": "ana@mail.es",
        "clave": CLAVE,
        "turnstile": "token",
    });
    if let (Some(base), Value::Object(cambios)) = (cuerpo.as_object_mut(), cambios) {
        base.extend(cambios);
    }
    cuerpo
}

async fn reservar(app: &Application, datos: Value) -> TestResponse {
    app.post("/reservas").header("origin", ORIGEN).json(datos).await
}

async fn dias(app: &Application) -> TestResponse {
    app.get("/dias?opcion=manicura-rusa-m").header("origin", ORIGEN).await
}

// GET /salud

#[laravel::test]
async fn salud_responde_200_sin_origin(app: Application) {
    montar(&app);
    let respuesta = app.get("/salud").await;
    assert_eq!(respuesta.status(), 200);
    assert_eq!(respuesta.json(), json!({"ok": true}));
}

// @s28: solo atiende a la web

async fn rechaza_con_403_y_sin_cors(app: &Application, origen: Option<&str>) {
    let dobles = montar(app);
    let mut peticion = app.post("/reservas").json(cuerpo(json!({})));
    if let Some(origen) = origen {
        peticion = peticion.header("origin", origen);
    }
    let respuesta = peticion.await;
    assert_eq!(respuesta.status(), 403);
    assert_eq!(respuesta.json(), json!({"codigo": "origen"}));
    assert_eq!(respuesta.header("access-control-allow-origin"), None);
    assert_eq!(dobles.google.eventos().len(), 0);
}

#[laravel::test]
async fn s28_rechaza_otro_origen(app: Application) {
    rechaza_con_403_y_sin_cors(&app, Some("https://evil.example")).await;
}

#[laravel::test]
async fn s28_rechaza_el_origen_con_barra_final(app: Application) {
    rechaza_con_403_y_sin_cors(&app, Some("https://cenit-digital.github.io/")).await;
}

#[laravel::test]
async fn s28_rechaza_sin_origin(app: Application) {
    rechaza_con_403_y_sin_cors(&app, None).await;
}

#[laravel::test]
async fn s28_rechaza_tambien_las_consultas_de_disponibilidad_de_otro_origen(app: Application) {
    montar(&app);
    let respuesta = app
        .get("/dias?opcion=manicura-rusa-m")
        .header("origin", "https://evil.example")
        .await;
    assert_eq!(respuesta.status(), 403);
}

#[laravel::test]
async fn s28_al_origen_de_la_web_le_responde_con_cors_exacto(app: Application) {
    montar(&app);
    let respuesta = dias(&app).await;
    assert_eq!(respuesta.status(), 200);
    assert_eq!(respuesta.header("access-control-allow-origin"), Some(ORIGEN));
}

#[laravel::test]
async fn s28_el_preflight_de_reservas_permite_post_y_content_type(app: Application) {
    montar(&app);
    let respuesta = app
        .request(Method::OPTIONS, "/reservas")
        .header("origin", ORIGEN)
        .header("access-control-request-method", "POST")
        .header("access-control-request-headers", "content-type")
        .await;
    assert_eq!(respuesta.status(), 204);
    assert_eq!(respuesta.header("access-control-allow-origin"), Some(ORIGEN));
    assert_eq!(respuesta.header("access-control-allow-methods"), Some("GET,POST"));
    assert_eq!(respuesta.header("access-control-allow-headers"), Some("Content-Type"));
    assert_eq!(respuesta.header("access-control-max-age"), Some("600"));
    // Lo que manda Hono (lo vio el comparador de la CI contra la imagen de TS).
    assert_eq!(respuesta.header("vary"), Some("Origin, Access-Control-Request-Headers"));
}

// GET /dias

#[laravel::test]
async fn dias_devuelve_30_dias_con_el_reloj_del_servidor_y_consulta_31_dias(app: Application) {
    let dobles = montar(&app);
    let json = dias(&app).await.json();
    let dias = json["dias"].as_array().unwrap();
    assert_eq!(dias.len(), 30);
    assert_eq!(dias[0], json!({"fecha": "2026-10-30", "estado": "disponible"}));
    assert_eq!(dias[2], json!({"fecha": "2026-11-01", "estado": "cerrado"}));
    assert_eq!(
        dobles.google.consultas(),
        [ConsultaOcupacion {
            calendarios: vec!["trabajadora-1".into(), "trabajadora-2".into()],
            desde: "2026-10-30T10:00:00.000Z".into(),
            hasta: "2026-11-30T10:00:00.000Z".into(),
        }]
    );
}

#[laravel::test]
async fn s27_dias_una_opcion_no_reservable_da_400_sin_consultar_google(app: Application) {
    let dobles = montar(&app);
    let respuesta = app
        .get("/dias?opcion=manicura-rusa-xl-xxl")
        .header("origin", ORIGEN)
        .await;
    assert_eq!(respuesta.status(), 400);
    assert_eq!(
        respuesta.json(),
        json!({"codigo": "peticion-invalida", "campo": "opcion"})
    );
    assert_eq!(dobles.google.consultas().len(), 0);
}

// GET /horas

#[laravel::test]
async fn horas_devuelve_las_horas_con_el_inicio_iso_utc_tal_cual(app: Application) {
    montar(&app);
    // Sábado 7-nov: de 10:00 a 14:00, servicio de 60 min (@s13).
    let json = app
        .get("/horas?opcion=manicura-rusa-m&fecha=2026-11-07")
        .header("origin", ORIGEN)
        .await
        .json();
    let horas = json["horas"].as_array().unwrap();
    let solo_horas: Vec<&str> = horas.iter().map(|h| h["hora"].as_str().unwrap()).collect();
    assert_eq!(
        solo_horas,
        ["10:00", "10:30", "11:00", "11:30", "12:00", "12:30", "13:00"]
    );
    assert_eq!(
        horas[0],
        json!({"hora": "10:00", "inicio": "2026-11-07T09:00:00.000Z", "fin": "2026-11-07T10:00:00.000Z"})
    );
}

#[laravel::test]
async fn horas_una_fecha_mal_escrita_da_400(app: Application) {
    montar(&app);
    for fecha in ["", "2026-11-7", "x2026-11-07", "2026-11-07x"] {
        let respuesta = app
            .get(format!("/horas?opcion=manicura-rusa-m&fecha={fecha}"))
            .header("origin", ORIGEN)
            .await;
        assert_eq!(respuesta.status(), 400, "{fecha:?}");
        assert_eq!(
            respuesta.json(),
            json!({"codigo": "peticion-invalida", "campo": "fecha"})
        );
    }
}

#[laravel::test]
async fn horas_sin_fecha_da_400(app: Application) {
    montar(&app);
    let respuesta = app.get("/horas?opcion=manicura-rusa-m").header("origin", ORIGEN).await;
    assert_eq!(respuesta.status(), 400);
}

#[laravel::test]
async fn s27_horas_una_opcion_inexistente_da_400(app: Application) {
    montar(&app);
    let respuesta = app
        .get("/horas?opcion=nada&fecha=2026-11-07")
        .header("origin", ORIGEN)
        .await;
    assert_eq!(respuesta.status(), 400);
    assert_eq!(
        respuesta.json(),
        json!({"codigo": "peticion-invalida", "campo": "opcion"})
    );
}

// POST /reservas

#[laravel::test]
async fn s20_201_con_la_cita_y_el_evento_creado(app: Application) {
    let dobles = montar(&app);
    let respuesta = reservar(&app, cuerpo(json!({}))).await;
    assert_eq!(respuesta.status(), 201);
    assert_eq!(respuesta.header("access-control-allow-origin"), Some(ORIGEN));
    assert_eq!(
        respuesta.json(),
        json!({"cita": {
            "opcion": "manicura-rusa-m",
            "inicio": "2026-11-03T09:00:00.000Z",
            "fin": "2026-11-03T10:00:00.000Z",
        }})
    );
    assert_eq!(dobles.google.eventos().len(), 1);
}

#[laravel::test]
async fn pasa_a_turnstile_la_primera_ip_de_x_forwarded_for(app: Application) {
    let dobles = montar(&app);
    app.post("/reservas")
        .header("origin", ORIGEN)
        .header("x-forwarded-for", "203.0.113.7 , 10.0.0.1")
        .json(cuerpo(json!({})))
        .await;
    assert_eq!(
        dobles.turnstile.llamadas(),
        [("token".to_owned(), Some("203.0.113.7".to_owned()), CLAVE.to_owned())]
    );
}

#[laravel::test]
async fn sin_x_forwarded_for_turnstile_va_sin_ip(app: Application) {
    let dobles = montar(&app);
    reservar(&app, cuerpo(json!({}))).await;
    assert_eq!(
        dobles.turnstile.llamadas(),
        [("token".to_owned(), None, CLAVE.to_owned())]
    );
}

#[laravel::test]
async fn s24_la_misma_peticion_dos_veces_da_201_las_dos_y_un_solo_evento(app: Application) {
    let dobles = montar(&app);
    let primera = reservar(&app, cuerpo(json!({}))).await;
    let segunda = reservar(&app, cuerpo(json!({}))).await;
    assert_eq!([primera.status(), segunda.status()], [201, 201]);
    assert_eq!(segunda.json(), primera.json());
    assert_eq!(dobles.google.eventos().len(), 1);
}

#[laravel::test]
async fn s22_409_con_el_aviso_de_hora_ocupada(app: Application) {
    let dobles = montar(&app);
    let ocupado = [("2026-11-03T09:00:00Z", "2026-11-03T10:00:00Z")];
    dobles.google.ocupar("trabajadora-1", &ocupado);
    dobles.google.ocupar("trabajadora-2", &ocupado);

    let respuesta = reservar(&app, cuerpo(json!({}))).await;
    assert_eq!(respuesta.status(), 409);
    assert_eq!(
        respuesta.json(),
        json!({"codigo": "hora-ocupada", "mensaje": "Esa hora acaba de ocuparse. Elige otra, por favor."})
    );
    assert_eq!(dobles.google.eventos().len(), 0);
}

#[laravel::test]
async fn s26_403_si_turnstile_no_pasa(app: Application) {
    let dobles = montar(&app);
    dobles.turnstile.pasa.store(false, Ordering::SeqCst);
    let respuesta = reservar(&app, cuerpo(json!({}))).await;
    assert_eq!(respuesta.status(), 403);
    assert_eq!(respuesta.json(), json!({"codigo": "verificacion"}));
    assert_eq!(dobles.google.eventos().len(), 0);
}

#[laravel::test]
async fn s27_400_con_la_opcion_manicura_rusa_xl_xxl(app: Application) {
    let dobles = montar(&app);
    let respuesta = reservar(&app, cuerpo(json!({"opcion": "manicura-rusa-xl-xxl"}))).await;
    assert_eq!(respuesta.status(), 400);
    assert_eq!(
        respuesta.json(),
        json!({"codigo": "peticion-invalida", "campo": "opcion"})
    );
    assert_eq!(dobles.turnstile.llamadas().len(), 0);
    assert_eq!(dobles.google.eventos().len(), 0);
}

#[laravel::test]
async fn un_json_roto_da_400(app: Application) {
    montar(&app);
    let respuesta = app
        .post("/reservas")
        .header("origin", ORIGEN)
        .header("content-type", "application/json")
        .body("{roto")
        .await;
    assert_eq!(respuesta.status(), 400);
    assert_eq!(
        respuesta.json(),
        json!({"codigo": "peticion-invalida", "campo": "cuerpo"})
    );
}

#[laravel::test]
async fn un_cuerpo_de_mas_de_16_kib_da_413(app: Application) {
    montar(&app);
    let respuesta = reservar(&app, cuerpo(json!({"nombre": "a".repeat(16 * 1024)}))).await;
    assert_eq!(respuesta.status(), 413);
    assert_eq!(
        respuesta.json(),
        json!({"codigo": "peticion-invalida", "campo": "cuerpo"})
    );
}

#[laravel::test]
async fn una_clave_ya_usada_con_otra_cita_da_400_en_el_campo_clave(app: Application) {
    montar(&app);
    reservar(&app, cuerpo(json!({}))).await;
    let respuesta = reservar(&app, cuerpo(json!({"inicio": "2026-11-03T10:00:00.000Z"}))).await;
    assert_eq!(respuesta.status(), 400);
    assert_eq!(
        respuesta.json(),
        json!({"codigo": "peticion-invalida", "campo": "clave"})
    );
}

#[laravel::test]
async fn s25_si_google_falla_503_con_la_salida_para_la_clienta_y_una_linea_en_el_log(app: Application) {
    let dobles = montar(&app);
    dobles.google.fallar_ocupacion("google freeBusy: HTTP 503");

    let respuesta = reservar(&app, cuerpo(json!({}))).await;
    assert_eq!(respuesta.status(), 503);
    assert_eq!(respuesta.header("access-control-allow-origin"), Some(ORIGEN));
    assert_eq!(
        respuesta.json(),
        json!({
            "codigo": "servicio-no-disponible",
            "mensaje": "No hemos podido completar la reserva. Inténtalo de nuevo o llámanos al 625 22 33 66.",
        })
    );
    assert_eq!(dobles.avisos.mensajes(), ["POST /reservas: google freeBusy: HTTP 503"]);
    assert_eq!(dobles.google.eventos().len(), 0);
}

#[laravel::test]
async fn s25_tambien_da_503_si_falla_la_disponibilidad(app: Application) {
    let dobles = montar(&app);
    dobles.google.fallar_ocupacion("x");
    assert_eq!(dias(&app).await.status(), 503);
}

// Caché de 60 s de la ocupación en /dias y /horas (Fase 8, #41)

#[laravel::test]
async fn cache_dos_dias_y_un_horas_seguidos_consultan_google_una_sola_vez(app: Application) {
    let dobles = montar(&app);
    assert_eq!(dias(&app).await.status(), 200);
    assert_eq!(dias(&app).await.status(), 200);
    let horas = app
        .get("/horas?opcion=manicura-rusa-m&fecha=2026-11-07")
        .header("origin", ORIGEN)
        .await;
    assert_eq!(horas.status(), 200);
    assert_eq!(
        dobles.google.consultas(),
        [ConsultaOcupacion {
            calendarios: vec!["trabajadora-1".into(), "trabajadora-2".into()],
            desde: "2026-10-30T10:00:00.000Z".into(),
            hasta: "2026-11-30T10:00:00.000Z".into(),
        }]
    );
}

#[laravel::test]
async fn cache_la_reserva_vuelve_a_consultar_y_al_crear_la_cita_se_vacia(app: Application) {
    let dobles = montar(&app);
    dias(&app).await;
    assert_eq!(reservar(&app, cuerpo(json!({}))).await.status(), 201);
    assert_eq!(dobles.google.consultas().len(), 2);
    dias(&app).await;
    assert_eq!(dobles.google.consultas().len(), 3);
}

#[laravel::test]
async fn cache_una_reserva_que_no_se_crea_no_vacia_la_cache(app: Application) {
    let dobles = montar(&app);
    dobles.turnstile.pasa.store(false, Ordering::SeqCst);
    dias(&app).await;
    assert_eq!(reservar(&app, cuerpo(json!({}))).await.status(), 403);
    dias(&app).await;
    assert_eq!(dobles.google.consultas().len(), 1);
}

// /metrics (H7): no está en `app.ts`; es la capa propia de métricas.

#[laravel::test]
async fn metrics_cuenta_las_peticiones_y_las_reservas_sin_origin(app: Application) {
    montar(&app);
    reservar(&app, cuerpo(json!({}))).await;
    let respuesta = app.get("/metrics").await;
    assert_eq!(respuesta.status(), 200);
    let texto = respuesta.text();
    assert!(
        texto.contains(r#"citas_peticiones_total{metodo="POST",ruta="/reservas",estado="201"} 1"#),
        "{texto}"
    );
    assert!(
        texto.contains(r#"citas_reservas_total{resultado="creada"} 1"#),
        "{texto}"
    );
}

// CORS también en las respuestas de error (como el `cors()` de Hono, que va antes de las rutas): sin ellas el navegador
// no deja a la web leer el motivo del 400, 403, 409 o 413.

fn con_cors(respuesta: &TestResponse) {
    assert_eq!(respuesta.header("access-control-allow-origin"), Some(ORIGEN));
    assert_eq!(respuesta.header("vary"), Some("Origin"));
}

#[laravel::test]
async fn cors_en_el_400_de_un_json_roto(app: Application) {
    montar(&app);
    let respuesta = app
        .post("/reservas")
        .header("origin", ORIGEN)
        .header("content-type", "application/json")
        .body("{roto")
        .await;
    assert_eq!(respuesta.status(), 400);
    con_cors(&respuesta);
}

#[laravel::test]
async fn cors_en_el_413_de_un_cuerpo_de_mas_de_16_kib(app: Application) {
    montar(&app);
    let respuesta = reservar(&app, cuerpo(json!({"nombre": "a".repeat(16 * 1024)}))).await;
    assert_eq!(respuesta.status(), 413);
    con_cors(&respuesta);
}

#[laravel::test]
async fn el_413_no_depende_del_content_type(app: Application) {
    montar(&app);
    let respuesta = app
        .post("/reservas")
        .header("origin", ORIGEN)
        .header("content-type", "text/plain")
        .body("x".repeat(16 * 1024 + 1))
        .await;
    assert_eq!(respuesta.status(), 413);
    assert_eq!(
        respuesta.json(),
        json!({"codigo": "peticion-invalida", "campo": "cuerpo"})
    );
    con_cors(&respuesta);
}

#[laravel::test]
async fn cors_en_el_400_de_validacion(app: Application) {
    montar(&app);
    let respuesta = reservar(&app, cuerpo(json!({"email": "no-es-un-email"}))).await;
    assert_eq!(respuesta.status(), 400);
    con_cors(&respuesta);
}

#[laravel::test]
async fn cors_en_el_403_de_turnstile(app: Application) {
    let dobles = montar(&app);
    dobles.turnstile.pasa.store(false, Ordering::SeqCst);
    let respuesta = reservar(&app, cuerpo(json!({}))).await;
    assert_eq!(respuesta.status(), 403);
    con_cors(&respuesta);
}

#[laravel::test]
async fn cors_en_el_409_de_hora_ocupada(app: Application) {
    let dobles = montar(&app);
    let ocupado = [("2026-11-03T09:00:00Z", "2026-11-03T10:00:00Z")];
    dobles.google.ocupar("trabajadora-1", &ocupado);
    dobles.google.ocupar("trabajadora-2", &ocupado);
    let respuesta = reservar(&app, cuerpo(json!({}))).await;
    assert_eq!(respuesta.status(), 409);
    con_cors(&respuesta);
}

#[laravel::test]
async fn cors_en_el_400_de_dias_y_horas(app: Application) {
    montar(&app);
    for (ruta, campo) in [
        ("/dias?opcion=nada", "opcion"),
        ("/horas?opcion=manicura-rusa-m&fecha=x", "fecha"),
    ] {
        let respuesta = app.get(ruta).header("origin", ORIGEN).await;
        assert_eq!(respuesta.status(), 400, "{ruta}");
        assert_eq!(
            respuesta.json(),
            json!({"codigo": "peticion-invalida", "campo": campo}),
            "{ruta}"
        );
        con_cors(&respuesta);
    }
}

#[laravel::test]
async fn el_preflight_de_otro_origen_da_403_sin_cabeceras_cors(app: Application) {
    montar(&app);
    for origen in [Some("https://evil.example"), None] {
        let mut peticion = app
            .request(Method::OPTIONS, "/reservas")
            .header("access-control-request-method", "POST")
            .header("access-control-request-headers", "content-type");
        if let Some(origen) = origen {
            peticion = peticion.header("origin", origen);
        }
        let respuesta = peticion.await;
        assert_eq!(respuesta.status(), 403, "{origen:?}");
        assert_eq!(respuesta.json(), json!({"codigo": "origen"}));
        for cabecera in [
            "access-control-allow-origin",
            "access-control-allow-methods",
            "access-control-allow-headers",
            "access-control-max-age",
        ] {
            assert_eq!(respuesta.header(cabecera), None, "{cabecera} con {origen:?}");
        }
    }
}

#[laravel::test]
async fn el_preflight_de_dias_y_horas_tambien_da_204(app: Application) {
    let dobles = montar(&app);
    for ruta in ["/dias", "/horas"] {
        let respuesta = app
            .request(Method::OPTIONS, ruta)
            .header("origin", ORIGEN)
            .header("access-control-request-method", "GET")
            .await;
        assert_eq!(respuesta.status(), 204, "{ruta}");
        assert_eq!(respuesta.header("access-control-allow-origin"), Some(ORIGEN));
        assert_eq!(respuesta.header("access-control-allow-methods"), Some("GET,POST"));
    }
    assert_eq!(dobles.google.consultas().len(), 0);
}

#[laravel::test]
async fn el_403_de_origen_no_lleva_ni_cors_ni_vary(app: Application) {
    montar(&app);
    let respuesta = app
        .get("/dias?opcion=manicura-rusa-m")
        .header("origin", "https://evil.example")
        .await;
    assert_eq!(respuesta.status(), 403);
    assert_eq!(respuesta.header("access-control-allow-origin"), None);
    assert_eq!(respuesta.header("vary"), None);
}
