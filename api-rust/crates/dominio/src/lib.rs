//! Dominio puro de la reserva de citas de Nails Lash Studio (backend `api-rust/`, nacido del spike «Laravel Rust»).
//!
//! Port de `src/lib/citas/{catalogo,disponibilidad}.ts`, `src/lib/horario.ts` (la parte que usa el backend) y de la
//! lógica sin red de `api/src/{validacion,mensajes,reservar}.ts`. Sin red, sin reloj propio (`ahora` se inyecta) y sin
//! depender de Laravel ni de tokio: lo comprueba la CI con `cargo tree -p dominio -e normal` (H2).
//!
//! Los datos del catálogo y del salón se incrustan desde `datos/*.json`, que genera `tools/exportar-datos.ts` a partir
//! de las mismas fuentes que la web (sin duplicarlos a mano).

pub mod catalogo;
pub mod disponibilidad;
pub mod horario;
pub mod mensajes;
pub mod negocio;
pub mod reserva;
pub mod tiempo;
pub mod validacion;
