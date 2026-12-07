//! La API de citas de Nails Lash Studio sobre Laravel for Rust (spike «Laravel Rust»; port de `api/`).
//!
//! La lógica pura vive en el crate `dominio`; aquí solo está lo que toca HTTP, el contenedor de servicios, el reloj del
//! framework y los servicios externos (Google, Turnstile y PostgreSQL).

mod aplicacion;
pub mod cache;
pub mod config;
pub mod http;
pub mod metricas;
pub mod reservar;
pub mod servicios;
pub mod testing;

pub use aplicacion::{configure, produccion};
