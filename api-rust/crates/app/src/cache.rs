//! La caché corta de la ocupación para `GET /dias` y `/horas` (port de `api/src/cache.ts`). Cada apertura del modal pide
//! días y horas; sin caché, cada una sería un `freeBusy` contra Google. La reserva NO pasa por aquí: vuelve a consultar
//! dentro del candado (T-8), así que un dato de hace unos segundos nunca da una doble reserva, como mucho un 409.
//!
//! - Guarda el CÁLCULO en curso (`Shared`): dos peticiones a la vez comparten uno solo.
//! - Un fallo no se guarda, para que la siguiente petición lo reintente.
//! - Si el reloj va hacia atrás, no se fía de lo guardado.
//! - `invalidar` la vacía (tras crear una cita, para que la hora ocupada deje de ofrecerse).

use std::future::Future;
use std::sync::{Mutex, MutexGuard, PoisonError};

use dominio::disponibilidad::CalendarioOcupado;
use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, Shared};
use jiff::Timestamp;

use crate::servicios::ErrorServicio;

type Calculo<T> = Shared<BoxFuture<'static, Result<T, ErrorServicio>>>;

struct Entrada<T> {
    id: u64,
    desde: i64,
    valor: Calculo<T>,
}

struct Estado<T> {
    siguiente: u64,
    guardado: Option<Entrada<T>>,
}

/// Una caché de un solo valor con caducidad.
pub struct CacheCorta<T: Clone> {
    milisegundos: i64,
    estado: Mutex<Estado<T>>,
}

impl<T: Clone> std::fmt::Debug for CacheCorta<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CacheCorta")
            .field("milisegundos", &self.milisegundos)
            .finish_non_exhaustive()
    }
}

/// La caché de la ocupación de los calendarios.
pub type CacheOcupacion = CacheCorta<Vec<CalendarioOcupado>>;

impl<T: Clone + Send + Sync + 'static> CacheCorta<T> {
    #[must_use]
    pub fn new(milisegundos: i64) -> Self {
        Self {
            milisegundos,
            estado: Mutex::new(Estado {
                siguiente: 0,
                guardado: None,
            }),
        }
    }

    fn estado(&self) -> MutexGuard<'_, Estado<T>> {
        self.estado.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lo guardado si tiene menos de la caducidad; si no, `calcular(ahora)`.
    ///
    /// # Errors
    ///
    /// El error del cálculo, que no se guarda.
    pub async fn obtener<F, Fut>(&self, ahora: Timestamp, calcular: F) -> Result<T, ErrorServicio>
    where
        F: FnOnce(Timestamp) -> Fut,
        Fut: Future<Output = Result<T, ErrorServicio>> + Send + 'static,
    {
        let t = ahora.as_millisecond();
        let (id, valor) = {
            let mut estado = self.estado();
            match &estado.guardado {
                Some(e) if t >= e.desde && t - e.desde < self.milisegundos => (e.id, e.valor.clone()),
                _ => {
                    let id = estado.siguiente;
                    estado.siguiente += 1;
                    let valor = calcular(ahora).boxed().shared();
                    estado.guardado = Some(Entrada {
                        id,
                        desde: t,
                        valor: valor.clone(),
                    });
                    (id, valor)
                }
            }
        };
        let resultado = valor.await;
        if resultado.is_err() {
            let mut estado = self.estado();
            // Un fallo antiguo no borra un cálculo posterior.
            if estado.guardado.as_ref().is_some_and(|e| e.id == id) {
                estado.guardado = None;
            }
        }
        resultado
    }

    /// Vacía la caché.
    pub fn invalidar(&self) {
        self.estado().guardado = None;
    }
}
