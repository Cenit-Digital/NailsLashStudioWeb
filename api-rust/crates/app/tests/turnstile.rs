//! La verificación de Turnstile con el cliente HTTP falso del framework (port de `api/src/turnstile.test.ts`).

use app::servicios::turnstile::{TurnstileCloudflare, URL_SITEVERIFY};
use app::servicios::{ErrorServicio, Turnstile};
use laravel::http::Method;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::Value;

const CLAVE: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

fn turnstile() -> TurnstileCloudflare {
    TurnstileCloudflare::new("secreto-de-pruebas".to_owned())
}

#[laravel::test]
async fn llama_a_siteverify_con_el_secreto_el_token_la_ip_y_la_clave_como_idempotency_key(_app: Application) {
    let http = client::fake()
        .with("*", json!({"success": true}))
        .prevent_stray_requests();
    turnstile()
        .verificar("token-del-widget", Some("203.0.113.7"), CLAVE)
        .await
        .unwrap();

    let enviadas = http.sent();
    assert_eq!(enviadas.len(), 1);
    assert_eq!(enviadas[0].url(), URL_SITEVERIFY);
    assert_eq!(*enviadas[0].method(), Method::POST);
    assert_eq!(enviadas[0].header("content-type"), Some("application/json"));
    assert_eq!(
        enviadas[0].json::<Value>().unwrap(),
        json!({
            "secret": "secreto-de-pruebas",
            "response": "token-del-widget",
            "remoteip": "203.0.113.7",
            "idempotency_key": CLAVE,
        })
    );
}

#[laravel::test]
async fn sin_ip_conocida_no_envia_remoteip(_app: Application) {
    let http = client::fake()
        .with("*", json!({"success": true}))
        .prevent_stray_requests();
    turnstile().verificar("token-del-widget", None, CLAVE).await.unwrap();
    let cuerpo = http.sent()[0].json::<Value>().unwrap();
    assert!(cuerpo.get("remoteip").is_none(), "{cuerpo}");
}

#[laravel::test]
async fn devuelve_true_si_cloudflare_dice_success_true(_app: Application) {
    let _http = client::fake()
        .with("*", json!({"success": true}))
        .prevent_stray_requests();
    assert_eq!(turnstile().verificar("t", Some("203.0.113.7"), CLAVE).await, Ok(true));
}

#[laravel::test]
async fn devuelve_false_si_la_verificacion_no_pasa(_app: Application) {
    for cuerpo in [
        json!({"success": false, "error-codes": ["invalid-input-response"]}),
        json!({"success": false, "error-codes": ["timeout-or-duplicate"]}),
        json!({"success": "true"}),
        json!({}),
    ] {
        let _http = client::fake().with("*", cuerpo.clone()).prevent_stray_requests();
        assert_eq!(
            turnstile().verificar("t", Some("203.0.113.7"), CLAVE).await,
            Ok(false),
            "{cuerpo}"
        );
    }
}

#[laravel::test]
async fn si_siteverify_responde_con_error_http_es_un_fallo_del_servicio(_app: Application) {
    let _http = client::fake()
        .with("*", client::response().status(500).json(json!({})))
        .prevent_stray_requests();
    assert_eq!(
        turnstile().verificar("t", Some("203.0.113.7"), CLAVE).await,
        Err(ErrorServicio("turnstile: HTTP 500".into()))
    );
}

#[laravel::test]
async fn un_error_interno_de_cloudflare_tambien_es_fallo_del_servicio(_app: Application) {
    let _http = client::fake()
        .with("*", json!({"success": false, "error-codes": ["internal-error"]}))
        .prevent_stray_requests();
    assert_eq!(
        turnstile().verificar("t", Some("203.0.113.7"), CLAVE).await,
        Err(ErrorServicio("turnstile: internal-error".into()))
    );
}

// Contrato con Cloudflare REAL (red): las claves secretas de prueba oficiales y su token ficticio
// (developers.cloudflare.com/turnstile/troubleshooting/testing/, comprobadas el 8-12-2026). Van con `--ignored` en un job
// aparte de la CI que tolera los fallos de red; el resto de la batería no sale a Internet.

/// El único token que aceptan las claves secretas de prueba.
const TOKEN_FICTICIO: &str = "XXXX.DUMMY.TOKEN.XXXX";

async fn contra_cloudflare(secreto: &str) -> Result<bool, ErrorServicio> {
    TurnstileCloudflare::new(secreto.to_owned())
        .verificar(TOKEN_FICTICIO, Some("203.0.113.7"), CLAVE)
        .await
}

#[laravel::test]
#[ignore = "sale a Internet: job «Contrato de Turnstile» de la CI, con --ignored"]
async fn contrato_la_clave_que_siempre_pasa_da_true(_app: Application) {
    assert_eq!(contra_cloudflare("1x0000000000000000000000000000000AA").await, Ok(true));
}

#[laravel::test]
#[ignore = "sale a Internet: job «Contrato de Turnstile» de la CI, con --ignored"]
async fn contrato_la_clave_que_siempre_falla_da_false(_app: Application) {
    assert_eq!(
        contra_cloudflare("2x0000000000000000000000000000000AA").await,
        Ok(false)
    );
}

#[laravel::test]
#[ignore = "sale a Internet: job «Contrato de Turnstile» de la CI, con --ignored"]
async fn contrato_un_token_ya_gastado_da_false_y_no_un_error(_app: Application) {
    assert_eq!(
        contra_cloudflare("3x0000000000000000000000000000000AA").await,
        Ok(false)
    );
}
