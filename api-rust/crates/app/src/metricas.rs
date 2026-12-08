//! Las métricas de Prometheus de la API (H7): el framework no trae `/metrics`, así que es una capa propia con
//! `prometheus-client` (la misma crate y versión que la Radio), registrada en el contenedor y alimentada por un
//! middleware global.
//!
//! | Métrica | Tipo | Qué mide |
//! | --- | --- | --- |
//! | `citas_peticiones_total{metodo,ruta,estado}` | counter | Peticiones atendidas, por ruta conocida y estado HTTP |
//! | `citas_reservas_total{resultado}` | counter | Intentos de reserva por resultado |

use std::sync::Mutex;

use laravel::http::{Next, Request, Response, header, middleware};
use laravel::prelude::Inject;
use prometheus_client::encoding::EncodeLabelSet;
use prometheus_client::encoding::text::encode;
use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::registry::Registry;

/// El `Content-Type` del formato de texto de Prometheus.
pub const TIPO_CONTENIDO: &str = "application/openmetrics-text; version=1.0.0; charset=utf-8";

const RUTAS: [&str; 5] = ["/salud", "/dias", "/horas", "/reservas", "/metrics"];

#[derive(Debug, Clone, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Peticion {
    metodo: String,
    ruta: String,
    estado: u16,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Reserva {
    resultado: String,
}

/// El registro y sus contadores.
#[derive(Debug)]
pub struct Metricas {
    registro: Mutex<Registry>,
    peticiones: Family<Peticion, Counter>,
    reservas: Family<Reserva, Counter>,
}

impl Default for Metricas {
    fn default() -> Self {
        let mut registro = Registry::default();
        let peticiones = Family::<Peticion, Counter>::default();
        let reservas = Family::<Reserva, Counter>::default();
        registro.register("citas_peticiones", "Peticiones atendidas", peticiones.clone());
        registro.register("citas_reservas", "Intentos de reserva por resultado", reservas.clone());
        Self {
            registro: Mutex::new(registro),
            peticiones,
            reservas,
        }
    }
}

impl Metricas {
    /// Cuenta una petición; las rutas desconocidas van juntas para no crear series sin límite.
    pub fn peticion(&self, metodo: &str, ruta: &str, estado: u16) {
        let ruta = RUTAS.iter().find(|r| **r == ruta).copied().unwrap_or("otra");
        self.peticiones
            .get_or_create(&Peticion {
                metodo: metodo.to_owned(),
                ruta: ruta.to_owned(),
                estado,
            })
            .inc();
    }

    /// Cuenta un intento de reserva.
    pub fn reserva(&self, resultado: &str) {
        self.reservas
            .get_or_create(&Reserva {
                resultado: resultado.to_owned(),
            })
            .inc();
    }

    /// El texto de `/metrics`.
    #[must_use]
    pub fn texto(&self) -> String {
        let mut salida = String::new();
        let registro = self.registro.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Escribir en un `String` no falla.
        let _ = encode(&mut salida, &registro);
        salida
    }
}

/// Middleware global: cuenta cada respuesta.
#[middleware]
pub async fn medir(metricas: Inject<Metricas>, request: Request, next: Next) -> Response {
    let metodo = request.method().as_str().to_owned();
    let ruta = request.path().to_owned();
    let respuesta = next.run(request).await;
    metricas.peticion(&metodo, &ruta, respuesta.status().as_u16());
    respuesta
}

/// `GET /metrics`.
pub async fn exponer(metricas: Inject<Metricas>) -> Response {
    let mut respuesta = Response::new(metricas.texto());
    if let Ok(tipo) = TIPO_CONTENIDO.parse() {
        respuesta.headers_mut().insert(header::CONTENT_TYPE, tipo);
    }
    respuesta
}
