//! El bloqueo de T-8 (enmendada) en PostgreSQL, un `pg_advisory_xact_lock` por día de Madrid (port de
//! `api/src/candado-pg.ts`). Lo suelta el COMMIT o el ROLLBACK de la transacción, así que una petición que muere a medias
//! no deja el día bloqueado. No guarda ninguna fila ni dato personal.
//!
//! Con tokio-postgres directo y un tope de conexiones, como el `pg.Pool` de `servidor.ts` (en producción, una: en el
//! PostgreSQL compartido, `citas_app` tiene CONNECTION LIMIT 2). Como node-postgres (libpq), si la URL no lleva
//! contraseña usa la de `PGPASSWORD`: en el clúster la URL va en un `ConfigMap` y la contraseña en un `Secret`. No usa la
//! capa de base de datos del framework: arrastraría sqlx y sus migraciones para una sola consulta. Lo cubre `tests/candado_pg.rs` con un PostgreSQL real.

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

/// El candado sobre PostgreSQL. Su `Debug` no muestra la URL ni la contraseña.
pub struct CandadoPg {
    url: String,
    /// La de `PGPASSWORD`: solo se usa si la URL no trae contraseña.
    password: Option<String>,
    /// Una por conexión: el tope del pool.
    permisos: Semaphore,
    libres: Mutex<Vec<Client>>,
}

impl std::fmt::Debug for CandadoPg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CandadoPg")
            .field("url", &"[oculta]")
            .field("password", &self.password.as_ref().map(|_| "[oculta]"))
            .field("permisos", &self.permisos.available_permits())
            .finish_non_exhaustive()
    }
}

impl CandadoPg {
    /// No conecta hasta la primera reserva; abre como mucho `conexiones` (al menos una).
    #[must_use]
    pub fn new(url: String, conexiones: usize) -> Self {
        Self {
            url,
            password: None,
            permisos: Semaphore::new(conexiones.max(1)),
            libres: Mutex::new(Vec::new()),
        }
    }

    /// La contraseña de `PGPASSWORD`, para una URL sin contraseña (una vacía no cuenta).
    #[must_use]
    pub fn con_password(mut self, password: Option<String>) -> Self {
        self.password = password.filter(|p| !p.is_empty());
        self
    }

    /// La configuración de conexión: la URL y, si no trae contraseña, la de `PGPASSWORD`.
    ///
    /// # Errors
    ///
    /// Si la URL no es válida.
    pub fn configuracion(&self) -> Result<tokio_postgres::Config, ErrorServicio> {
        let mut config: tokio_postgres::Config = self.url.parse().map_err(|e| pg(&e))?;
        // Como libpq y node-postgres, una contraseña vacía en la URL cuenta como ninguna.
        if config.get_password().is_none_or(<[u8]>::is_empty)
            && let Some(password) = &self.password
        {
            config.password(password.as_str());
        }
        Ok(config)
    }

    fn libres(&self) -> std::sync::MutexGuard<'_, Vec<Client>> {
        self.libres.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

async fn conectar(config: &tokio_postgres::Config) -> Result<Client, ErrorServicio> {
    let (cliente, conexion) = config.connect(NoTls).await.map_err(|e| pg(&e))?;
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
            None => conectar(&self.configuracion()?).await?,
        };
        let (resultado, rota) = en_transaccion(&mut cliente, fecha, trabajo).await;
        if !rota {
            self.libres().push(cliente);
        }
        resultado
    }
}
