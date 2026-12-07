//! Los servicios externos de la reserva como contratos del contenedor (`Inject<dyn …>`), para cambiarlos por dobles en
//! los tests con `app.swap_as` (port de las interfaces de `api/src/{google,reservar}.ts`).

pub mod avisos;
pub mod candado_pg;
pub mod google;
pub mod turnstile;

use std::future::Future;
use std::pin::Pin;

use async_trait::async_trait;
use dominio::disponibilidad::CalendarioOcupado;
use dominio::mensajes::Correo;
use dominio::reserva::Resultado;

/// Un servicio del que depende la reserva (Google, Turnstile, PostgreSQL) falla o responde algo inesperado. La API
/// responde 503 sin crear nada (@s25: fallo cerrado) y la clienta puede reintentar.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ErrorServicio(pub String);

/// Lo que se lee de un evento de la web: dónde está y qué se reservó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventoWeb {
    pub calendario: String,
    pub opcion: String,
    pub inicio: String,
}

/// Un evento que crea la web.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventoNuevo {
    /// Id determinista (base32hex) derivado de la clave de la reserva.
    pub id: String,
    pub titulo: String,
    pub descripcion: String,
    pub inicio: String,
    pub fin: String,
    pub clave: String,
    pub opcion: String,
}

/// Google Calendar y Gmail.
#[async_trait]
pub trait Google: Send + Sync {
    /// `freeBusy` de los calendarios, en el orden pedido (el orden fija «la primera libre»).
    async fn ocupacion(
        &self,
        calendarios: &[String],
        desde: &str,
        hasta: &str,
    ) -> Result<Vec<CalendarioOcupado>, ErrorServicio>;

    /// El evento con ese id en el primer calendario que lo tenga y no esté cancelado.
    async fn buscar_evento(&self, calendarios: &[String], id: &str) -> Result<Option<EventoWeb>, ErrorServicio>;

    /// `true` si se creó; `false` si ese id ya existía en el calendario (409).
    async fn insertar_evento(&self, calendario: &str, evento: &EventoNuevo) -> Result<bool, ErrorServicio>;

    async fn enviar_correo(&self, para: &str, correo: &Correo, responder_a: Option<&str>) -> Result<(), ErrorServicio>;
}

/// Cloudflare Turnstile (@s26).
#[async_trait]
pub trait Turnstile: Send + Sync {
    /// `true` si Cloudflare da el token por bueno; `Err` si el fallo es suyo.
    async fn verificar(&self, token: &str, ip: Option<&str>, clave: &str) -> Result<bool, ErrorServicio>;
}

/// El trabajo que se hace con el día bloqueado.
pub type Trabajo<'a> = Pin<Box<dyn Future<Output = Result<Resultado, ErrorServicio>> + Send + 'a>>;

/// El bloqueo exclusivo de un día de Madrid (T-8 enmendada).
#[async_trait]
pub trait Candado: Send + Sync {
    /// Ejecuta `trabajo` con el día `YYYY-MM-DD` bloqueado en exclusiva.
    async fn con_dia(&self, fecha: &str, trabajo: Trabajo<'_>) -> Result<Resultado, ErrorServicio>;
}

/// El log técnico; nunca recibe datos personales.
pub trait Avisos: Send + Sync {
    fn avisar(&self, mensaje: &str);
}

/// Los datos de la reserva que no son secretos de un servicio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ajustes {
    /// Los calendarios de las trabajadoras, en orden de preferencia.
    pub calendarios: Vec<String>,
    pub email_salon: String,
}
