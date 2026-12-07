//! El bloqueo de T-8 (enmendada) en PostgreSQL, un `pg_advisory_xact_lock` por día de Madrid (port de
//! `api/src/candado-pg.ts`). Lo suelta el COMMIT o el ROLLBACK de la transacción, así que una petición que muere a medias
//! no deja el día bloqueado. No guarda ninguna fila ni dato personal.
//!
//! Con tokio-postgres directo y un tope de conexiones, como el `pg.Pool` de `servidor.ts` (en producción, una: en el
//! PostgreSQL compartido, `citas_app` tiene CONNECTION LIMIT 2). No usa la capa de base de datos del framework:
//! arrastraría sqlx y sus migraciones para una sola consulta. Lo cubre `tests/candado_pg.rs` con un PostgreSQL real.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use dominio::reserva::Resultado;
use tokio::sync::Semaphore;
use tokio_postgres::{Client, NoTls, Transaction};

use super::{Candado, ErrorServicio, Trabajo};

/// Con una sola conexión, una segunda reserva la espera mientras la primera hace sus llamadas a Google dentro del
/// candado (cada una corta a los 10 s): 30 s cubren ese trabajo sin convertir la espera en un 503.
const ESPERA_CONEXION: Duration = Duration::from_secs(30);

fn pg(error: &tokio_postgres::Error) -> ErrorServicio {
    ErrorServicio(format!("postgres: {error}"))
}

/// El candado sobre PostgreSQL.
#[derive(Debug)]
pub struct CandadoPg {
    url: String,
    /// Una por conexión: el tope del pool.
    permisos: Semaphore,
    libres: Mutex<Vec<Client>>,
}

impl CandadoPg {
    /// No conecta hasta la primera reserva; abre como mucho `conexiones` (al menos una).
    #[must_use]
    pub fn new(url: String, conexiones: usize) -> Self {
        Self {
            url,
            permisos: Semaphore::new(conexiones.max(1)),
            libres: Mutex::new(Vec::new()),
        }
    }

    fn libres(&self) -> std::sync::MutexGuard<'_, Vec<Client>> {
        self.libres.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

async fn conectar(url: &str) -> Result<Client, ErrorServicio> {
    let (cliente, conexion) = tokio_postgres::connect(url, NoTls).await.map_err(|e| pg(&e))?;
    // Sin esto, el error de una conexión inactiva (PostgreSQL reiniciado) se perdería: queda en el log y la siguiente
    // reserva reconecta.
    tokio::spawn(async move {
        if let Err(error) = conexion.await {
            tracing::warn!("[citas-api] PostgreSQL: {error}");
        }
    });
    cliente
        .batch_execute("SET idle_in_transaction_session_timeout = 60000")
        .await
        .map_err(|e| pg(&e))?;
    Ok(cliente)
}

async fn bloqueado(
    transaccion: &Transaction<'_>,
    fecha: &str,
    trabajo: Trabajo<'_>,
) -> Result<Resultado, ErrorServicio> {
    // Si otra reserva del mismo día se atasca, esta no espera para siempre: falla y la API da 503.
    transaccion
        .batch_execute("SET LOCAL lock_timeout = '20s'")
        .await
        .map_err(|e| pg(&e))?;
    transaccion
        .execute(
            "SELECT pg_advisory_xact_lock(hashtext($1))",
            &[&format!("citas:{fecha}")],
        )
        .await
        .map_err(|e| pg(&e))?;
    trabajo.await
}

/// El resultado y si la conexión quedó inservible (ni el ROLLBACK funcionó: podría seguir con el bloqueo abierto).
async fn en_transaccion(
    cliente: &mut Client,
    fecha: &str,
    trabajo: Trabajo<'_>,
) -> (Result<Resultado, ErrorServicio>, bool) {
    let transaccion = match cliente.transaction().await {
        Ok(transaccion) => transaccion,
        Err(error) => return (Err(pg(&error)), true),
    };
    match bloqueado(&transaccion, fecha, trabajo).await {
        Ok(resultado) => match transaccion.commit().await {
            Ok(()) => (Ok(resultado), false),
            Err(error) => (Err(pg(&error)), true),
        },
        Err(error) => {
            let rota = transaccion.rollback().await.is_err();
            (Err(error), rota)
        }
    }
}

#[async_trait]
impl Candado for CandadoPg {
    async fn con_dia(&self, fecha: &str, trabajo: Trabajo<'_>) -> Result<Resultado, ErrorServicio> {
        let _permiso = tokio::time::timeout(ESPERA_CONEXION, self.permisos.acquire())
            .await
            .map_err(|_| ErrorServicio("postgres: sin conexión libre en 30 s".to_owned()))?
            .map_err(|_| ErrorServicio("postgres: pool cerrado".to_owned()))?;
        let libre = self.libres().pop().filter(|cliente| !cliente.is_closed());
        let mut cliente = match libre {
            Some(cliente) => cliente,
            None => conectar(&self.url).await?,
        };
        let (resultado, rota) = en_transaccion(&mut cliente, fecha, trabajo).await;
        if !rota {
            self.libres().push(cliente);
        }
        resultado
    }
}
