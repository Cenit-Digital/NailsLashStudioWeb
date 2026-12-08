//! El log técnico de la API (el `avisar` de `api/src/servidor.ts`), con `tracing`.

use super::Avisos;

/// Escribe cada aviso como `warn` con el prefijo de la API.
#[derive(Debug, Clone, Copy, Default)]
pub struct AvisosLog;

impl Avisos for AvisosLog {
    fn avisar(&self, mensaje: &str) {
        tracing::warn!("[citas-api] {mensaje}");
    }
}
