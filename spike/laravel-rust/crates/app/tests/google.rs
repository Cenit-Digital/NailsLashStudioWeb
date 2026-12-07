//! El cliente de Google con el cliente HTTP falso del framework (port de `api/src/google.test.ts`). El reloj del token
//! es el de la aplicación del test (`travel_to`).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use app::servicios::google::{ConfigGoogle, GoogleApi};
use app::servicios::{ErrorServicio, EventoNuevo, EventoWeb, Google};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use dominio::disponibilidad::{CalendarioOcupado, PeriodoOcupado};
use dominio::mensajes::Correo;
use jiff::Timestamp;
use laravel::http::client::{self, FakeResponse, HttpFake, Request};
use laravel::testing::prelude::*;
use serde_json::Value;

const URL_TOKEN: &str = "https://oauth2.googleapis.com/token";
const CAL: &str = "https://www.googleapis.com/calendar/v3";
const ID: &str = "cita0f8fad5bd9cb469fa16570867728950e";

/// El reloj de los tests: 1 000 000 ms.
const RELOJ: Timestamp = Timestamp::constant(1_000, 0);

fn respuesta(estado: u16, cuerpo: Value) -> FakeResponse {
    client::response().status(estado).json(cuerpo)
}

fn token() -> FakeResponse {
    respuesta(200, json!({"access_token": "acceso-1", "expires_in": 3599}))
}

fn google() -> GoogleApi {
    GoogleApi::new(ConfigGoogle {
        client_id: "id-cliente".into(),
        client_secret: "secreto-cliente".into(),
        refresh_token: "refresco".into(),
        remitente: "citas@cenit.es".into(),
    })
}

/// Un Google falso: el token siempre se canjea; lo demás responde `responder(url)`.
fn fake(responder: impl Fn(&str) -> FakeResponse + Send + Sync + 'static) -> HttpFake {
    client::fake()
        .with("*", move |peticion: &Request| {
            if peticion.url() == URL_TOKEN {
                token()
            } else {
                responder(peticion.url())
            }
        })
        .prevent_stray_requests()
}

fn calendario_a_libre(_: &str) -> FakeResponse {
    respuesta(200, json!({"calendars": {"a": {"busy": []}}}))
}

fn canjes(http: &HttpFake) -> usize {
    http.sent().iter().filter(|p| p.url() == URL_TOKEN).count()
}

fn libre(id: &str) -> CalendarioOcupado {
    CalendarioOcupado {
        id: id.to_owned(),
        busy: Vec::new(),
    }
}

fn a() -> Vec<String> {
    vec!["a".to_owned()]
}

// Token de acceso (OAuth con refresh token, A-32)

#[laravel::test]
async fn canjea_el_refresh_token_y_usa_el_access_token_como_bearer(app: Application) {
    app.travel_to(RELOJ);
    let http = fake(calendario_a_libre);
    google()
        .ocupacion(&a(), "2026-11-03T00:00:00.000Z", "2026-11-04T00:00:00.000Z")
        .await
        .unwrap();

    let enviadas = http.sent();
    assert_eq!(enviadas[0].url(), URL_TOKEN);
    assert_eq!(enviadas[0].method().as_str(), "POST");
    assert_eq!(
        enviadas[0].header("content-type"),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(
        enviadas[0].data(),
        json!({
            "grant_type": "refresh_token",
            "client_id": "id-cliente",
            "client_secret": "secreto-cliente",
            "refresh_token": "refresco",
        })
    );
    assert_eq!(enviadas[1].header("authorization"), Some("Bearer acceso-1"));
    assert_eq!(enviadas[1].header("content-type"), Some("application/json"));
}

#[laravel::test]
async fn reutiliza_el_token_hasta_60_s_antes_de_que_caduque_y_luego_lo_renueva(app: Application) {
    app.travel_to(RELOJ);
    let http = fake(calendario_a_libre);
    let google = google();

    google.ocupacion(&a(), "x", "y").await.unwrap();
    let casi = RELOJ.as_millisecond() + (3599 - 60) * 1000 - 1;
    app.travel_to(Timestamp::from_millisecond(casi).unwrap());
    google.ocupacion(&a(), "x", "y").await.unwrap();
    assert_eq!(canjes(&http), 1);

    app.travel_to(Timestamp::from_millisecond(casi + 1).unwrap());
    google.ocupacion(&a(), "x", "y").await.unwrap();
    assert_eq!(canjes(&http), 2);
}

#[laravel::test]
async fn si_el_canje_falla_token_revocado_es_un_fallo_del_servicio(app: Application) {
    app.travel_to(RELOJ);
    let _http = client::fake()
        .with("*", respuesta(400, json!({"error": "invalid_grant"})))
        .prevent_stray_requests();
    assert_eq!(
        google().ocupacion(&a(), "x", "y").await,
        Err(ErrorServicio("google token: HTTP 400".into()))
    );
}

#[laravel::test]
async fn tras_un_canje_fallido_la_siguiente_llamada_vuelve_a_canjear(app: Application) {
    app.travel_to(RELOJ);
    let canjes = Arc::new(AtomicUsize::new(0));
    let contados = Arc::clone(&canjes);
    let _http = client::fake()
        .with("*", move |peticion: &Request| {
            if peticion.url() != URL_TOKEN {
                return respuesta(200, json!({"calendars": {"a": {"busy": []}}}));
            }
            if contados.fetch_add(1, Ordering::SeqCst) == 0 {
                respuesta(500, json!({"error": "temporal"}))
            } else {
                token()
            }
        })
        .prevent_stray_requests();
    let google = google();
    assert_eq!(
        google.ocupacion(&a(), "x", "y").await,
        Err(ErrorServicio("google token: HTTP 500".into()))
    );
    assert_eq!(google.ocupacion(&a(), "x", "y").await, Ok(vec![libre("a")]));
}

#[laravel::test]
async fn dos_llamadas_en_paralelo_comparten_un_solo_canje(app: Application) {
    app.travel_to(RELOJ);
    let http = fake(calendario_a_libre);
    let google = google();
    let calendarios = a();
    let (x, y) = tokio::join!(
        google.ocupacion(&calendarios, "x", "y"),
        google.ocupacion(&calendarios, "x", "y")
    );
    assert!(x.is_ok() && y.is_ok());
    assert_eq!(canjes(&http), 1);
}

// ocupacion (freeBusy.query)

#[laravel::test]
async fn consulta_los_calendarios_en_madrid_y_los_devuelve_en_el_mismo_orden_pedido(app: Application) {
    app.travel_to(RELOJ);
    let http = fake(|_| {
        respuesta(
            200,
            json!({"calendars": {
                "b": {"busy": [{"start": "2026-11-03T10:00:00+01:00", "end": "2026-11-03T11:00:00+01:00"}]},
                "a": {"busy": []},
            }}),
        )
    });
    let ocupacion = google()
        .ocupacion(
            &["a".to_owned(), "b".to_owned()],
            "2026-11-03T00:00:00.000Z",
            "2026-11-04T00:00:00.000Z",
        )
        .await
        .unwrap();

    assert_eq!(
        ocupacion,
        [
            libre("a"),
            CalendarioOcupado {
                id: "b".into(),
                busy: vec![PeriodoOcupado {
                    start: "2026-11-03T10:00:00+01:00".into(),
                    end: "2026-11-03T11:00:00+01:00".into(),
                }],
            },
        ]
    );
    let enviadas = http.sent();
    assert_eq!(enviadas[1].url(), format!("{CAL}/freeBusy"));
    assert_eq!(enviadas[1].method().as_str(), "POST");
    assert_eq!(
        enviadas[1].json::<Value>().unwrap(),
        json!({
            "timeMin": "2026-11-03T00:00:00.000Z",
            "timeMax": "2026-11-04T00:00:00.000Z",
            "timeZone": "Europe/Madrid",
            "items": [{"id": "a"}, {"id": "b"}],
        })
    );
}

#[laravel::test]
async fn los_errors_de_un_calendario_son_fallo_cerrado_aunque_traiga_busy_vacio(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(|_| {
        respuesta(
            200,
            json!({"calendars": {"a": {"busy": [], "errors": [{"domain": "global", "reason": "notFound"}]}}}),
        )
    });
    assert_eq!(
        google().ocupacion(&a(), "x", "y").await,
        Err(ErrorServicio("google freeBusy: errors en a".into()))
    );
}

#[laravel::test]
async fn un_errors_vacio_no_es_un_fallo(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(|_| respuesta(200, json!({"calendars": {"a": {"busy": [], "errors": []}}})));
    assert_eq!(google().ocupacion(&a(), "x", "y").await, Ok(vec![libre("a")]));
}

#[laravel::test]
async fn un_calendario_que_falta_en_la_respuesta_es_fallo_cerrado(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(calendario_a_libre);
    assert_eq!(
        google().ocupacion(&["a".to_owned(), "b".to_owned()], "x", "y").await,
        Err(ErrorServicio("google freeBusy: errors en b".into()))
    );
}

#[laravel::test]
async fn una_respuesta_sin_calendars_es_fallo_cerrado(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(|_| respuesta(200, json!({})));
    assert!(google().ocupacion(&a(), "x", "y").await.is_err());
}

#[laravel::test]
async fn un_error_http_de_freebusy_es_fallo_del_servicio(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(|_| respuesta(503, json!({})));
    assert_eq!(
        google().ocupacion(&a(), "x", "y").await,
        Err(ErrorServicio("google freeBusy: HTTP 503".into()))
    );
}

// buscarEvento (idempotencia, @s24)

#[laravel::test]
async fn pide_el_evento_por_su_id_en_cada_calendario_y_devuelve_el_primero_que_lo_tiene(app: Application) {
    app.travel_to(RELOJ);
    let http = fake(|url| {
        if url.contains("cal%40b") {
            respuesta(
                200,
                json!({
                    "status": "confirmed",
                    "extendedProperties": {"private": {"opcion": "manicura-rusa-m", "inicio": "2026-11-03T09:00:00.000Z"}},
                }),
            )
        } else {
            respuesta(404, json!({"error": "notFound"}))
        }
    });
    let calendarios = ["cal@a".to_owned(), "cal@b".to_owned()];
    assert_eq!(
        google().buscar_evento(&calendarios, ID).await,
        Ok(Some(EventoWeb {
            calendario: "cal@b".into(),
            opcion: "manicura-rusa-m".into(),
            inicio: "2026-11-03T09:00:00.000Z".into(),
        }))
    );
    let enviadas = http.sent();
    let llamadas: Vec<String> = enviadas[1..]
        .iter()
        .map(|p| format!("{} {}", p.method(), p.url()))
        .collect();
    assert_eq!(
        llamadas,
        [
            format!("GET {CAL}/calendars/cal%40a/events/{ID}"),
            format!("GET {CAL}/calendars/cal%40b/events/{ID}"),
        ]
    );
    assert_eq!(enviadas[1].header("authorization"), Some("Bearer acceso-1"));
}

#[laravel::test]
async fn null_si_ningun_calendario_lo_tiene_404_o_410(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(|url| {
        if url.contains("cal%40a") {
            respuesta(404, json!({}))
        } else {
            respuesta(410, json!({}))
        }
    });
    let calendarios = ["cal@a".to_owned(), "cal@b".to_owned()];
    assert_eq!(google().buscar_evento(&calendarios, ID).await, Ok(None));
}

#[laravel::test]
async fn un_evento_cancelado_borrado_por_el_salon_no_cuenta(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(|_| respuesta(200, json!({"status": "cancelled"})));
    assert_eq!(google().buscar_evento(&["cal@a".to_owned()], ID).await, Ok(None));
}

#[laravel::test]
async fn un_evento_sin_propiedades_privadas_devuelve_campos_vacios(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(|_| respuesta(200, json!({"status": "confirmed"})));
    assert_eq!(
        google().buscar_evento(&["cal@a".to_owned()], ID).await,
        Ok(Some(EventoWeb {
            calendario: "cal@a".into(),
            opcion: String::new(),
            inicio: String::new(),
        }))
    );
}

#[laravel::test]
async fn otro_error_http_de_events_get_es_fallo_del_servicio(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(|_| respuesta(500, json!({})));
    assert_eq!(
        google().buscar_evento(&["cal@a".to_owned()], ID).await,
        Err(ErrorServicio("google events.get: HTTP 500".into()))
    );
}

// insertarEvento (@s20)

fn evento() -> EventoNuevo {
    EventoNuevo {
        id: ID.into(),
        titulo: "Manicura · X (Uña Mediana) — Ana".into(),
        descripcion: "Reserva hecha en la web.".into(),
        inicio: "2026-11-03T09:00:00.000Z".into(),
        fin: "2026-11-03T10:00:00.000Z".into(),
        clave: "0f8fad5b-d9cb-469f-a165-70867728950e".into(),
        opcion: "manicura-rusa-m".into(),
    }
}

#[laravel::test]
async fn inserta_el_evento_con_id_determinista_zona_de_madrid_propiedades_privadas_y_aviso(app: Application) {
    app.travel_to(RELOJ);
    let http = fake(|_| respuesta(200, json!({"id": ID})));
    assert_eq!(google().insertar_evento("cal@a", &evento()).await, Ok(true));

    let enviadas = http.sent();
    assert_eq!(enviadas[1].url(), format!("{CAL}/calendars/cal%40a/events"));
    assert_eq!(enviadas[1].method().as_str(), "POST");
    assert_eq!(enviadas[1].header("authorization"), Some("Bearer acceso-1"));
    assert_eq!(
        enviadas[1].json::<Value>().unwrap(),
        json!({
            "id": ID,
            "summary": "Manicura · X (Uña Mediana) — Ana",
            "description": "Reserva hecha en la web.",
            "start": {"dateTime": "2026-11-03T09:00:00.000Z", "timeZone": "Europe/Madrid"},
            "end": {"dateTime": "2026-11-03T10:00:00.000Z", "timeZone": "Europe/Madrid"},
            "extendedProperties": {
                "private": {
                    "origen": "web-citas",
                    "clave": "0f8fad5b-d9cb-469f-a165-70867728950e",
                    "opcion": "manicura-rusa-m",
                    "inicio": "2026-11-03T09:00:00.000Z",
                },
            },
            "reminders": {"useDefault": false, "overrides": [{"method": "popup", "minutes": 60}]},
        })
    );
}

#[laravel::test]
async fn false_si_ese_id_ya_existe_en_el_calendario_409(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(|_| respuesta(409, json!({})));
    assert_eq!(google().insertar_evento("cal@a", &evento()).await, Ok(false));
}

#[laravel::test]
async fn otro_error_http_de_events_insert_es_fallo_del_servicio(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(|_| respuesta(403, json!({})));
    assert_eq!(
        google().insertar_evento("cal@a", &evento()).await,
        Err(ErrorServicio("google events.insert: HTTP 403".into()))
    );
}

// enviarCorreo (Gmail API, @s21)

fn decodificar(peticion: &Request) -> String {
    let cuerpo: Value = peticion.json().unwrap_or_else(|error| panic!("{error}"));
    let raw = cuerpo["raw"].as_str().unwrap_or_default();
    assert!(
        raw.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
        "{raw}"
    );
    let bytes = URL_SAFE_NO_PAD.decode(raw).unwrap_or_else(|error| panic!("{error}"));
    String::from_utf8(bytes).unwrap_or_else(|error| panic!("{error}"))
}

#[laravel::test]
async fn envia_un_mensaje_mime_en_utf8_desde_el_remitente_con_reply_to(app: Application) {
    app.travel_to(RELOJ);
    let http = fake(|_| respuesta(200, json!({"id": "m1"})));
    let correo = Correo {
        asunto: "Nueva cita web: Ana, martes".into(),
        texto: "Clienta: Ana\nMañana".into(),
    };
    google()
        .enviar_correo("salon@nails.es", &correo, Some("ana@mail.es"))
        .await
        .unwrap();

    let enviadas = http.sent();
    assert_eq!(
        enviadas[1].url(),
        "https://gmail.googleapis.com/gmail/v1/users/me/messages/send"
    );
    assert_eq!(enviadas[1].method().as_str(), "POST");
    assert_eq!(enviadas[1].header("authorization"), Some("Bearer acceso-1"));
    let mime = decodificar(&enviadas[1]);
    let (cabeceras, cuerpo) = mime.split_once("\r\n\r\n").unwrap();
    assert_eq!(
        cabeceras.split("\r\n").collect::<Vec<_>>(),
        [
            "From: citas@cenit.es".to_owned(),
            "To: salon@nails.es".to_owned(),
            "Reply-To: ana@mail.es".to_owned(),
            format!(
                "Subject: =?UTF-8?B?{}?=",
                STANDARD.encode("Nueva cita web: Ana, martes")
            ),
            "MIME-Version: 1.0".to_owned(),
            "Content-Type: text/plain; charset=UTF-8".to_owned(),
            "Content-Transfer-Encoding: base64".to_owned(),
        ]
    );
    assert_eq!(
        String::from_utf8(STANDARD.decode(cuerpo).unwrap()).unwrap(),
        "Clienta: Ana\nMañana"
    );
}

#[laravel::test]
async fn parte_el_cuerpo_base64_en_lineas_de_76_caracteres(app: Application) {
    app.travel_to(RELOJ);
    let http = fake(|_| respuesta(200, json!({"id": "m1"})));
    let texto = "ñ".repeat(100);
    let correo = Correo {
        asunto: "a".into(),
        texto: texto.clone(),
    };
    google().enviar_correo("ana@mail.es", &correo, None).await.unwrap();
    let mime = decodificar(&http.sent()[1]);
    let partes: Vec<&str> = mime.split("\r\n\r\n").collect();
    assert_eq!(partes.len(), 2);
    let esperado = STANDARD.encode(&texto);
    assert_eq!(esperado.len(), 268);
    assert_eq!(
        partes[1].split("\r\n").collect::<Vec<_>>(),
        [
            &esperado[0..76],
            &esperado[76..152],
            &esperado[152..228],
            &esperado[228..]
        ]
    );
}

#[laravel::test]
async fn sin_reply_to_no_pone_esa_cabecera(app: Application) {
    app.travel_to(RELOJ);
    let http = fake(|_| respuesta(200, json!({"id": "m1"})));
    let correo = Correo {
        asunto: "a".into(),
        texto: "b".into(),
    };
    google().enviar_correo("ana@mail.es", &correo, None).await.unwrap();
    let mime = decodificar(&http.sent()[1]);
    let (cabeceras, _) = mime.split_once("\r\n\r\n").unwrap();
    assert_eq!(
        cabeceras.split("\r\n").take(3).collect::<Vec<_>>(),
        [
            "From: citas@cenit.es".to_owned(),
            "To: ana@mail.es".to_owned(),
            format!("Subject: =?UTF-8?B?{}?=", STANDARD.encode("a")),
        ]
    );
}

#[laravel::test]
async fn un_error_http_de_gmail_es_fallo_del_servicio(app: Application) {
    app.travel_to(RELOJ);
    let _http = fake(|_| respuesta(429, json!({})));
    let correo = Correo {
        asunto: "a".into(),
        texto: "b".into(),
    };
    assert_eq!(
        google().enviar_correo("a@b.es", &correo, None).await,
        Err(ErrorServicio("google gmail.send: HTTP 429".into()))
    );
}
