//! La verificación de Cloudflare Turnstile en el servidor (@s26; port de `api/src/turnstile.ts`).
//! Referencia: developers.cloudflare.com/turnstile/get-started/server-side-validation/
//!
//! Cada token vale una sola vez, pero `idempotency_key` permite repetir la validación del mismo token. Se usa la clave
//! de la reserva, así el doble clic (@s24) no se rechaza como `timeout-or-duplicate`.

use async_trait::async_trait;
use jiff::ToSpan as _;
use laravel::http::client;
use serde_json::{Value, json};

use super::{ErrorServicio, Turnstile};

/// La URL de `siteverify`.
pub const URL_SITEVERIFY: &str = "https://challenges.cloudflare.com/turnstile/v0/siteverify";

/// El verificador real, con el secreto del entorno.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnstileCloudflare {
    secreto: String,
}

impl TurnstileCloudflare {
    #[must_use]
    pub fn new(secreto: String) -> Self {
        Self { secreto }
    }
}

#[async_trait]
impl Turnstile for TurnstileCloudflare {
    async fn verificar(&self, token: &str, ip: Option<&str>, clave: &str) -> Result<bool, ErrorServicio> {
        let mut cuerpo = json!({"secret": self.secreto, "response": token, "idempotency_key": clave});
        // Sin IP conocida no se envía remoteip.
        if let (Some(ip), Some(objeto)) = (ip, cuerpo.as_object_mut()) {
            objeto.insert("remoteip".to_owned(), Value::from(ip));
        }
        let respuesta = client::post(URL_SITEVERIFY)
            .json(cuerpo)
            .timeout(10.seconds())
            .await
            .map_err(|error| ErrorServicio(format!("turnstile: {error}")))?;
        if !respuesta.successful() {
            return Err(ErrorServicio(format!(
                "turnstile: HTTP {}",
                respuesta.status().as_u16()
            )));
        }
        let cuerpo: Value = respuesta
            .json()
            .map_err(|error| ErrorServicio(format!("turnstile: {error}")))?;
        let interno = cuerpo["error-codes"]
            .as_array()
            .is_some_and(|codigos| codigos.iter().any(|c| c == "internal-error"));
        if interno {
            return Err(ErrorServicio("turnstile: internal-error".to_owned()));
        }
        Ok(cuerpo["success"] == true)
    }
}
