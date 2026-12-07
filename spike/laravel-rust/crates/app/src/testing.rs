//! La aplicación de los tests y sus dobles (port de `api/src/dobles.ts`; no es código de producción: `produccion` no
//! lo usa). `#[laravel::test]` construye cada aplicación con [`create`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use dominio::disponibilidad::{CalendarioOcupado, PeriodoOcupado};
use dominio::mensajes::Correo;
use dominio::reserva::Resultado;
use laravel::Application;
use laravel::foundation::ApplicationBuilder;

use crate::servicios::{Ajustes, Avisos, Candado, ErrorServicio, EventoNuevo, EventoWeb, Google, Trabajo, Turnstile};

/// Los calendarios de los tests.
pub const CALENDARIOS: [&str; 2] = ["trabajadora-1", "trabajadora-2"];

/// Una aplicación nueva para un test, con los dobles por defecto.
#[must_use]
pub fn create() -> Application {
    configure().create()
}

/// La configuración de los tests: el entorno `testing` y los dobles en el contenedor.
#[must_use]
pub fn configure() -> ApplicationBuilder {
    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_DEBUG", "true"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
            ("OTEL_SDK_DISABLED", "true"),
        ])
        .with_services(|app| {
            app.instance_as(Arc::new(GoogleEnMemoria::new(&CALENDARIOS)) as Arc<dyn Google>);
            app.instance_as(Arc::new(CandadoEnMemoria::default()) as Arc<dyn Candado>);
            app.instance_as(Arc::new(TurnstileDoble::default()) as Arc<dyn Turnstile>);
            app.instance_as(Arc::new(AvisosEnMemoria::default()) as Arc<dyn Avisos>);
            app.instance(ajustes(&CALENDARIOS));
        })
}

/// Los ajustes de los tests con estos calendarios.
#[must_use]
pub fn ajustes(calendarios: &[&str]) -> Ajustes {
    Ajustes {
        calendarios: calendarios.iter().map(|c| (*c).to_owned()).collect(),
        email_salon: "salon@nails.es".to_owned(),
    }
}

fn bloquear<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Una consulta de `freeBusy` que recibió el doble.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsultaOcupacion {
    pub calendarios: Vec<String>,
    pub desde: String,
    pub hasta: String,
}

/// Un correo que envió el doble.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorreoEnviado {
    pub para: String,
    pub correo: Correo,
    pub responder_a: Option<String>,
}

/// Un Google Calendar en memoria que, como el real, acepta solapes (A-32) y rechaza un id repetido con 409.
#[derive(Debug, Default)]
pub struct GoogleEnMemoria {
    pub ocupado: Mutex<HashMap<String, Vec<PeriodoOcupado>>>,
    pub eventos: Mutex<Vec<(String, EventoNuevo)>>,
    pub correos: Mutex<Vec<CorreoEnviado>>,
    pub consultas: Mutex<Vec<ConsultaOcupacion>>,
    /// Espera artificial dentro de `ocupacion`, para entrelazar peticiones concurrentes.
    pub espera_ms: AtomicU64,
    pub falla_correo: AtomicBool,
    /// Si tiene un mensaje, `ocupacion` falla con él (el `mockRejectedValue` de los tests de Vitest).
    pub falla_ocupacion: Mutex<Option<String>>,
    /// `buscar_evento` no encuentra nada (el `mockResolvedValue(null)` de los tests de Vitest).
    pub sin_busqueda: AtomicBool,
}

impl GoogleEnMemoria {
    #[must_use]
    pub fn new(calendarios: &[&str]) -> Self {
        let doble = Self::default();
        bloquear(&doble.ocupado).extend(calendarios.iter().map(|c| ((*c).to_owned(), Vec::new())));
        doble
    }

    /// Ocupa un calendario con estos periodos `(start, end)`.
    pub fn ocupar(&self, calendario: &str, periodos: &[(&str, &str)]) {
        bloquear(&self.ocupado).insert(
            calendario.to_owned(),
            periodos
                .iter()
                .map(|(start, end)| PeriodoOcupado {
                    start: (*start).to_owned(),
                    end: (*end).to_owned(),
                })
                .collect(),
        );
    }

    /// Hace fallar `ocupacion`.
    pub fn fallar_ocupacion(&self, mensaje: &str) {
        *bloquear(&self.falla_ocupacion) = Some(mensaje.to_owned());
    }

    #[must_use]
    pub fn eventos(&self) -> Vec<(String, EventoNuevo)> {
        bloquear(&self.eventos).clone()
    }

    #[must_use]
    pub fn correos(&self) -> Vec<CorreoEnviado> {
        bloquear(&self.correos).clone()
    }

    #[must_use]
    pub fn consultas(&self) -> Vec<ConsultaOcupacion> {
        bloquear(&self.consultas).clone()
    }
}

#[async_trait]
impl Google for GoogleEnMemoria {
    async fn ocupacion(
        &self,
        calendarios: &[String],
        desde: &str,
        hasta: &str,
    ) -> Result<Vec<CalendarioOcupado>, ErrorServicio> {
        if let Some(mensaje) = bloquear(&self.falla_ocupacion).clone() {
            return Err(ErrorServicio(mensaje));
        }
        bloquear(&self.consultas).push(ConsultaOcupacion {
            calendarios: calendarios.to_vec(),
            desde: desde.to_owned(),
            hasta: hasta.to_owned(),
        });
        // La foto se toma al consultar; la espera simula la red antes de que llegue la respuesta.
        let foto: Vec<CalendarioOcupado> = {
            let ocupado = bloquear(&self.ocupado);
            calendarios
                .iter()
                .map(|id| CalendarioOcupado {
                    id: id.clone(),
                    busy: ocupado.get(id).cloned().unwrap_or_default(),
                })
                .collect()
        };
        tokio::time::sleep(Duration::from_millis(self.espera_ms.load(Ordering::SeqCst))).await;
        Ok(foto)
    }

    async fn buscar_evento(&self, calendarios: &[String], id: &str) -> Result<Option<EventoWeb>, ErrorServicio> {
        if self.sin_busqueda.load(Ordering::SeqCst) {
            return Ok(None);
        }
        Ok(bloquear(&self.eventos)
            .iter()
            .find(|(calendario, evento)| evento.id == id && calendarios.contains(calendario))
            .map(|(calendario, evento)| EventoWeb {
                calendario: calendario.clone(),
                opcion: evento.opcion.clone(),
                inicio: evento.inicio.clone(),
            }))
    }

    async fn insertar_evento(&self, calendario: &str, evento: &EventoNuevo) -> Result<bool, ErrorServicio> {
        let mut eventos = bloquear(&self.eventos);
        if eventos.iter().any(|(c, e)| c == calendario && e.id == evento.id) {
            return Ok(false);
        }
        eventos.push((calendario.to_owned(), evento.clone()));
        if let Some(periodos) = bloquear(&self.ocupado).get_mut(calendario) {
            periodos.push(PeriodoOcupado {
                start: evento.inicio.clone(),
                end: evento.fin.clone(),
            });
        }
        Ok(true)
    }

    async fn enviar_correo(&self, para: &str, correo: &Correo, responder_a: Option<&str>) -> Result<(), ErrorServicio> {
        if self.falla_correo.load(Ordering::SeqCst) {
            return Err(ErrorServicio("smtp caído".to_owned()));
        }
        bloquear(&self.correos).push(CorreoEnviado {
            para: para.to_owned(),
            correo: correo.clone(),
            responder_a: responder_a.map(str::to_owned),
        });
        Ok(())
    }
}

/// Un candado en memoria que serializa por día, como `pg_advisory_xact_lock`.
#[derive(Debug, Default)]
pub struct CandadoEnMemoria {
    pub dias: Mutex<Vec<String>>,
    colas: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl CandadoEnMemoria {
    #[must_use]
    pub fn dias(&self) -> Vec<String> {
        bloquear(&self.dias).clone()
    }
}

#[async_trait]
impl Candado for CandadoEnMemoria {
    async fn con_dia(&self, fecha: &str, trabajo: Trabajo<'_>) -> Result<Resultado, ErrorServicio> {
        bloquear(&self.dias).push(fecha.to_owned());
        let cola = Arc::clone(bloquear(&self.colas).entry(fecha.to_owned()).or_default());
        let _turno = cola.lock().await;
        trabajo.await
    }
}

/// Sin bloqueo: para demostrar que el test de @s23 detecta su falta.
#[derive(Debug, Default)]
pub struct SinCandado;

#[async_trait]
impl Candado for SinCandado {
    async fn con_dia(&self, _fecha: &str, trabajo: Trabajo<'_>) -> Result<Resultado, ErrorServicio> {
        trabajo.await
    }
}

/// Una llamada a Turnstile: `(token, ip, clave)`.
pub type LlamadaTurnstile = (String, Option<String>, String);

/// Un Turnstile que dice que sí (o que no) y apunta las llamadas.
#[derive(Debug)]
pub struct TurnstileDoble {
    pub pasa: AtomicBool,
    pub llamadas: Mutex<Vec<LlamadaTurnstile>>,
}

impl Default for TurnstileDoble {
    fn default() -> Self {
        Self {
            pasa: AtomicBool::new(true),
            llamadas: Mutex::default(),
        }
    }
}

impl TurnstileDoble {
    #[must_use]
    pub fn llamadas(&self) -> Vec<LlamadaTurnstile> {
        bloquear(&self.llamadas).clone()
    }
}

#[async_trait]
impl Turnstile for TurnstileDoble {
    async fn verificar(&self, token: &str, ip: Option<&str>, clave: &str) -> Result<bool, ErrorServicio> {
        bloquear(&self.llamadas).push((token.to_owned(), ip.map(str::to_owned), clave.to_owned()));
        Ok(self.pasa.load(Ordering::SeqCst))
    }
}

/// El log en memoria.
#[derive(Debug, Default)]
pub struct AvisosEnMemoria {
    pub mensajes: Mutex<Vec<String>>,
}

impl AvisosEnMemoria {
    #[must_use]
    pub fn mensajes(&self) -> Vec<String> {
        bloquear(&self.mensajes).clone()
    }
}

impl Avisos for AvisosEnMemoria {
    fn avisar(&self, mensaje: &str) {
        bloquear(&self.mensajes).push(mensaje.to_owned());
    }
}
