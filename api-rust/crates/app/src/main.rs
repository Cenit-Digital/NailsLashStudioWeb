//! Arranque del backend de citas (port de `api/src/servidor.ts`): une la configuración del entorno con las piezas
//! reales. Sin lógica propia.

use std::process::ExitCode;

fn main() -> ExitCode {
    match app::config::leer_config(|nombre| std::env::var(nombre).ok()) {
        Ok(config) => app::produccion(config).run(),
        Err(error) => {
            eprintln!("[citas-api] {error}");
            ExitCode::FAILURE
        }
    }
}
