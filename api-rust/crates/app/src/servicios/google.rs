//! El cliente de Google con el cliente HTTP del framework (port de `api/src/google.ts`): OAuth con el refresh token de
//! la cuenta dueña de los calendarios, `freeBusy.query`, `events.get`, `events.insert` y Gmail `messages.send`.
//!
//! Toda respuesta inesperada es [`ErrorServicio`]: fallo cerrado, la API no reserva a ciegas. Cada llamada corta a los
//! 10 s: sin plazo, un Google colgado retendría el bloqueo del día y la conexión de PostgreSQL.

use std::fmt::Write as _;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use dominio::disponibilidad::{CalendarioOcupado, PeriodoOcupado};
use dominio::mensajes::Correo;
use futures_util::future::try_join_all;
use jiff::ToSpan as _;
use laravel::http::client::{self, PendingRequest, Response};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::{ErrorServicio, EventoNuevo, EventoWeb, Google};

const URL_TOKEN: &str = "https://oauth2.googleapis.com/token";
const URL_CALENDAR: &str = "https://www.googleapis.com/calendar/v3";
const URL_GMAIL: &str = "https://gmail.googleapis.com/gmail/v1/users/me/messages/send";
const PLAZO_S: i32 = 10;

/// Los secretos de Google, que llegan del entorno.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigGoogle {
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
    /// La dirección desde la que se envían los emails (la de la cuenta autorizada).
    pub remitente: String,
}

/// El access token vigente y cuándo hay que renovarlo (ms).
#[derive(Debug)]
struct Acceso {
    token: String,
    caduca: i64,
}

/// El cliente real de Google.
#[derive(Debug)]
pub struct GoogleApi {
    config: ConfigGoogle,
    /// El candado también hace que las llamadas en paralelo compartan un solo canje.
    acceso: Mutex<Option<Acceso>>,
}

fn ahora_ms() -> i64 {
    laravel::now().timestamp().as_millisecond()
}

fn falla(operacion: &str, respuesta: &Response) -> ErrorServicio {
    ErrorServicio(format!("google {operacion}: HTTP {}", respuesta.status().as_u16()))
}

fn sin_respuesta(operacion: &str, error: &client::Error) -> ErrorServicio {
    ErrorServicio(format!("google {operacion}: {error}"))
}

/// `encodeURIComponent`: todo menos `A-Z a-z 0-9 - _ . ! ~ * ' ( )`, en UTF-8.
fn codificar_componente(texto: &str) -> String {
    texto.bytes().fold(String::new(), |mut salida, byte| {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            salida.push(char::from(byte));
        } else {
            // Escribir en un String no falla.
            let _ = write!(salida, "%{byte:02X}");
        }
        salida
    })
}

fn url_calendario(calendario: &str) -> String {
    format!("{URL_CALENDAR}/calendars/{}/events", codificar_componente(calendario))
}

/// El mensaje MIME de un correo de texto en UTF-8: asunto codificado (RFC 2047) y cuerpo en base64 en líneas de 76
/// caracteres como mucho (RFC 2045).
#[must_use]
pub fn mime(remitente: &str, para: &str, correo: &Correo, responder_a: Option<&str>) -> String {
    let mut cabeceras = vec![format!("From: {remitente}"), format!("To: {para}")];
    if let Some(responder_a) = responder_a {
        cabeceras.push(format!("Reply-To: {responder_a}"));
    }
    cabeceras.extend([
        format!("Subject: =?UTF-8?B?{}?=", STANDARD.encode(&correo.asunto)),
        "MIME-Version: 1.0".to_owned(),
        "Content-Type: text/plain; charset=UTF-8".to_owned(),
        "Content-Transfer-Encoding: base64".to_owned(),
    ]);
    let cuerpo = STANDARD.encode(&correo.texto);
    // El base64 es ASCII: cada trozo de bytes es texto válido.
    let lineas: Vec<&str> = cuerpo
        .as_bytes()
        .chunks(76)
        .filter_map(|trozo| std::str::from_utf8(trozo).ok())
        .collect();
    format!("{}\r\n\r\n{}", cabeceras.join("\r\n"), lineas.join("\r\n"))
}

impl GoogleApi {
    #[must_use]
    pub fn new(config: ConfigGoogle) -> Self {
        Self {
            config,
            acceso: Mutex::new(None),
        }
    }

    /// El access token vigente; lo renueva 60 s antes de que caduque. Un canje fallido no se guarda: la siguiente
    /// llamada vuelve a canjear.
    async fn token(&self) -> Result<String, ErrorServicio> {
        let mut acceso = self.acceso.lock().await;
        if let Some(vigente) = acceso.as_ref()
            && ahora_ms() < vigente.caduca
        {
            return Ok(vigente.token.clone());
        }
        let respuesta = client::post(URL_TOKEN)
            .form([
                ("grant_type", "refresh_token"),
                ("client_id", self.config.client_id.as_str()),
                ("client_secret", self.config.client_secret.as_str()),
                ("refresh_token", self.config.refresh_token.as_str()),
            ])
            .timeout(PLAZO_S.seconds())
            .await
            .map_err(|error| sin_respuesta("token", &error))?;
        if !respuesta.successful() {
            return Err(falla("token", &respuesta));
        }
        let cuerpo: Value = respuesta.json().map_err(|error| sin_respuesta("token", &error))?;
        let (Some(token), Some(segundos)) = (cuerpo["access_token"].as_str(), cuerpo["expires_in"].as_i64()) else {
            return Err(ErrorServicio("google token: respuesta sin access_token".to_owned()));
        };
        *acceso = Some(Acceso {
            token: token.to_owned(),
            caduca: ahora_ms() + (segundos - 60) * 1000,
        });
        Ok(token.to_owned())
    }

    /// Una llamada autenticada con JSON y con plazo.
    async fn llamar(&self, operacion: &str, peticion: PendingRequest) -> Result<Response, ErrorServicio> {
        let token = self.token().await?;
        peticion
            .token(token)
            .header("content-type", "application/json")
            .timeout(PLAZO_S.seconds())
            .await
            .map_err(|error| sin_respuesta(operacion, &error))
    }

    async fn evento_en(&self, calendario: &str, id: &str) -> Result<Option<EventoWeb>, ErrorServicio> {
        let url = format!("{}/{id}", url_calendario(calendario));
        let respuesta = self.llamar("events.get", client::get(url)).await?;
        let estado = respuesta.status().as_u16();
        if estado == 404 || estado == 410 {
            return Ok(None);
        }
        if !respuesta.successful() {
            return Err(falla("events.get", &respuesta));
        }
        let evento: Value = respuesta.json().map_err(|error| sin_respuesta("events.get", &error))?;
        if evento["status"] == "cancelled" {
            return Ok(None);
        }
        let privada = |campo: &str| {
            evento["extendedProperties"]["private"][campo]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        Ok(Some(EventoWeb {
            calendario: calendario.to_owned(),
            opcion: privada("opcion"),
            inicio: privada("inicio"),
        }))
    }
}

#[async_trait]
impl Google for GoogleApi {
    async fn ocupacion(
        &self,
        calendarios: &[String],
        desde: &str,
        hasta: &str,
    ) -> Result<Vec<CalendarioOcupado>, ErrorServicio> {
        let cuerpo = json!({
            "timeMin": desde,
            "timeMax": hasta,
            "timeZone": "Europe/Madrid",
            "items": calendarios.iter().map(|id| json!({"id": id})).collect::<Vec<_>>(),
        });
        let respuesta = self
            .llamar(
                "freeBusy",
                client::post(format!("{URL_CALENDAR}/freeBusy")).json(cuerpo),
            )
            .await?;
        if !respuesta.successful() {
            return Err(falla("freeBusy", &respuesta));
        }
        let cuerpo: Value = respuesta.json().map_err(|error| sin_respuesta("freeBusy", &error))?;
        calendarios
            .iter()
            .map(|id| {
                let calendario = &cuerpo["calendars"][id];
                let errores = calendario["errors"].as_array().is_some_and(|e| !e.is_empty());
                let busy = calendario["busy"]
                    .as_array()
                    .filter(|_| !errores)
                    .ok_or_else(|| ErrorServicio(format!("google freeBusy: errors en {id}")))?;
                Ok(CalendarioOcupado {
                    id: id.clone(),
                    busy: busy
                        .iter()
                        .map(|p| PeriodoOcupado {
                            start: p["start"].as_str().unwrap_or_default().to_owned(),
                            end: p["end"].as_str().unwrap_or_default().to_owned(),
                        })
                        .collect(),
                })
            })
            .collect()
    }

    async fn buscar_evento(&self, calendarios: &[String], id: &str) -> Result<Option<EventoWeb>, ErrorServicio> {
        let encontrados = try_join_all(calendarios.iter().map(|calendario| self.evento_en(calendario, id))).await?;
        Ok(encontrados.into_iter().flatten().next())
    }

    async fn insertar_evento(&self, calendario: &str, evento: &EventoNuevo) -> Result<bool, ErrorServicio> {
        let cuerpo = json!({
            "id": evento.id,
            "summary": evento.titulo,
            "description": evento.descripcion,
            "start": {"dateTime": evento.inicio, "timeZone": "Europe/Madrid"},
            "end": {"dateTime": evento.fin, "timeZone": "Europe/Madrid"},
            "extendedProperties": {
                "private": {
                    "origen": "web-citas",
                    "clave": evento.clave,
                    "opcion": evento.opcion,
                    "inicio": evento.inicio,
                },
            },
            "reminders": {"useDefault": false, "overrides": [{"method": "popup", "minutes": 60}]},
        });
        let respuesta = self
            .llamar("events.insert", client::post(url_calendario(calendario)).json(cuerpo))
            .await?;
        if respuesta.status().as_u16() == 409 {
            return Ok(false);
        }
        if !respuesta.successful() {
            return Err(falla("events.insert", &respuesta));
        }
        Ok(true)
    }

    async fn enviar_correo(&self, para: &str, correo: &Correo, responder_a: Option<&str>) -> Result<(), ErrorServicio> {
        let mensaje = mime(&self.config.remitente, para, correo, responder_a);
        let cuerpo = json!({"raw": URL_SAFE_NO_PAD.encode(mensaje)});
        let respuesta = self.llamar("gmail.send", client::post(URL_GMAIL).json(cuerpo)).await?;
        if !respuesta.successful() {
            return Err(falla("gmail.send", &respuesta));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codifica_como_encode_uri_component() {
        assert_eq!(codificar_componente("cal@a"), "cal%40a");
        assert_eq!(codificar_componente("a b/ñ-_.!~*'()"), "a%20b%2F%C3%B1-_.!~*'()");
    }
}
