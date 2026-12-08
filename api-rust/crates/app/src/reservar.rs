//! Confirmar una reserva (@s20-@s26; port de `api/src/reservar.ts`). Orden, y por qué:
//!
//! 1. Turnstile (@s26), antes de tocar Google o PostgreSQL.
//! 2. Bloqueo del DÍA en Madrid (`pg_advisory_xact_lock`, T-8 enmendada). Va por día y no por trabajadora: el doble clic
//!    debe ver la reserva del primero ANTES de elegir trabajadora, o la segunda petición, viendo ocupada a la 1,
//!    reservaría a la 2 (@s24).
//! 3. Dentro del bloqueo:
//!    - idempotencia: si ya hay un evento con el id de esta clave, se devuelve esa cita;
//!    - `freeBusy` del hueco pedido y `trabajadora_para_hueco` con el reloj del servidor (@s22);
//!    - `events.insert` con id determinista, una red extra (A-32): Calendar acepta solapes.
//! 4. Fuera del bloqueo, los emails (@s21). Si fallan, la cita sigue creada y queda en el log.

use std::sync::Arc;

use dominio::disponibilidad::{Consulta, trabajadora_para_hueco};
use dominio::mensajes::{descripcion_evento, email_clienta, email_salon, fecha_madrid, titulo_evento};
use dominio::reserva::{Preparada, Resultado};
use jiff::Timestamp;

use crate::servicios::{Ajustes, Avisos, Candado, ErrorServicio, EventoNuevo, Google, Turnstile};

/// Lo que necesita una reserva.
#[derive(Clone)]
pub struct Dependencias {
    pub google: Arc<dyn Google>,
    pub candado: Arc<dyn Candado>,
    pub turnstile: Arc<dyn Turnstile>,
    pub avisos: Arc<dyn Avisos>,
    pub ajustes: Arc<Ajustes>,
}

impl std::fmt::Debug for Dependencias {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dependencias")
            .field("ajustes", &self.ajustes)
            .finish_non_exhaustive()
    }
}

/// Lo que se hace con el día bloqueado.
async fn con_el_dia_bloqueado(
    reserva: &Preparada,
    ahora: Timestamp,
    deps: &Dependencias,
) -> Result<Resultado, ErrorServicio> {
    let calendarios = &deps.ajustes.calendarios;
    if let Some(previo) = deps.google.buscar_evento(calendarios, &reserva.id).await? {
        return Ok(reserva.ante_previo(&previo.opcion, &previo.inicio));
    }

    let peticion = &reserva.valida.peticion;
    let ocupacion = deps
        .google
        .ocupacion(calendarios, &peticion.inicio, &reserva.cita.fin)
        .await?;
    let consulta = Consulta::new(ahora, reserva.valida.minutos, &ocupacion);
    let Some(trabajadora) = trabajadora_para_hueco(&peticion.inicio, &consulta) else {
        return Ok(Resultado::HoraOcupada);
    };

    let datos = reserva.datos();
    let evento = EventoNuevo {
        id: reserva.id.clone(),
        titulo: titulo_evento(&datos),
        descripcion: descripcion_evento(&datos),
        inicio: peticion.inicio.clone(),
        fin: reserva.cita.fin.clone(),
        clave: peticion.clave.clone(),
        opcion: peticion.opcion.clone(),
    };
    let creado = deps.google.insertar_evento(&trabajadora, &evento).await?;
    Ok(if creado {
        Resultado::Creada(reserva.cita.clone())
    } else {
        Resultado::HoraOcupada
    })
}

/// Intenta la reserva con el reloj del servidor (`ahora`, nunca el del navegador).
///
/// # Errors
///
/// El [`ErrorServicio`] de Turnstile, el candado o Google: la API responde 503 y no se ha creado nada.
pub async fn reservar(
    reserva: &Preparada,
    ip: Option<&str>,
    ahora: Timestamp,
    deps: &Dependencias,
) -> Result<Resultado, ErrorServicio> {
    let peticion = &reserva.valida.peticion;
    if !deps
        .turnstile
        .verificar(&peticion.turnstile, ip, &peticion.clave)
        .await?
    {
        return Ok(Resultado::Verificacion);
    }

    let resultado = deps
        .candado
        .con_dia(
            &fecha_madrid(reserva.inicio),
            Box::pin(con_el_dia_bloqueado(reserva, ahora, deps)),
        )
        .await?;

    match &resultado {
        // Si el proceso cayó entre el insert y los emails, la repetición no los reenvía: queda rastro aquí.
        Resultado::Repetida(_) => deps.avisos.avisar(&format!("reserva repetida ({})", reserva.id)),
        Resultado::Creada(_) => {
            let datos = reserva.datos();
            let (a_la_clienta, al_salon) = (email_clienta(&datos), email_salon(&datos));
            let envios = futures_util::future::join(
                deps.google.enviar_correo(&peticion.email, &a_la_clienta, None),
                deps.google
                    .enviar_correo(&deps.ajustes.email_salon, &al_salon, Some(&peticion.email)),
            )
            .await;
            for envio in [envios.0, envios.1] {
                if let Err(error) = envio {
                    deps.avisos
                        .avisar(&format!("email de confirmación no enviado ({}): {error}", reserva.id));
                }
            }
        }
        _ => {}
    }
    Ok(resultado)
}
