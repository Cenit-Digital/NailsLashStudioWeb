//! Las decisiones puras de una reserva (la parte sin red de `api/src/reservar.ts` y del `switch` de `api/src/app.ts`):
//! el id determinista del evento, la cita confirmada, qué hacer si el evento ya existe y cómo se responde cada
//! resultado por HTTP. La orquestación (Turnstile, candado, Google y emails) vive en el crate `app`.

use jiff::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};

use crate::mensajes::DatosCita;
use crate::negocio::negocio;
use crate::tiempo::{MS_POR_MINUTO, desde_ms, iso_utc};
use crate::validacion::Valida;

/// Lo que se devuelve a la web al confirmar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cita {
    pub opcion: String,
    pub inicio: String,
    pub fin: String,
}

/// El resultado de intentar reservar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resultado {
    Creada(Cita),
    Repetida(Cita),
    HoraOcupada,
    Verificacion,
    ClaveReutilizada,
}

/// El 409 de una hora que se acaba de ocupar.
pub const MENSAJE_HORA_OCUPADA: &str = "Esa hora acaba de ocuparse. Elige otra, por favor.";

/// El texto del 503: la salida para la clienta es llamar al salón (@s25).
#[must_use]
pub fn mensaje_servicio_no_disponible() -> String {
    format!(
        "No hemos podido completar la reserva. Inténtalo de nuevo o llámanos al {}.",
        negocio().telefono
    )
}

/// El cuerpo del 503.
#[must_use]
pub fn cuerpo_servicio_no_disponible() -> Value {
    json!({"codigo": "servicio-no-disponible", "mensaje": mensaje_servicio_no_disponible()})
}

/// Un UUID sin guiones es hexadecimal, que cabe en el base32hex que exige el id de Calendar.
#[must_use]
pub fn id_evento(clave: &str) -> String {
    format!("cita{}", clave.replace('-', ""))
}

/// Una reserva validada con todo lo derivado: el id del evento, los instantes y la cita que se devolverá.
#[derive(Debug, Clone)]
pub struct Preparada {
    pub valida: Valida,
    pub id: String,
    pub inicio: Timestamp,
    pub fin: Timestamp,
    pub cita: Cita,
}

impl Preparada {
    /// Deriva el fin (`inicio + minutos`). `None` solo si el inicio no fuera un instante (la validación lo impide).
    #[must_use]
    pub fn new(valida: Valida) -> Option<Self> {
        let inicio = crate::tiempo::instante(&valida.peticion.inicio)?;
        let fin = desde_ms(inicio.as_millisecond() + i64::from(valida.minutos) * MS_POR_MINUTO)?;
        let cita = Cita {
            opcion: valida.peticion.opcion.clone(),
            inicio: valida.peticion.inicio.clone(),
            fin: iso_utc(fin),
        };
        Some(Self {
            id: id_evento(&valida.peticion.clave),
            inicio,
            fin,
            cita,
            valida,
        })
    }

    /// Los datos para los textos del evento y los emails.
    #[must_use]
    pub fn datos(&self) -> DatosCita<'_> {
        let p = &self.valida.peticion;
        DatosCita {
            encontrada: self.valida.encontrada,
            inicio: self.inicio,
            fin: self.fin,
            minutos: self.valida.minutos,
            nombre: &p.nombre,
            telefono: &p.telefono,
            email: &p.email,
        }
    }

    /// Si ya hay un evento con este id: la misma opción y el mismo inicio es la reserva repetida (idempotencia); otra
    /// cosa es una clave reutilizada.
    #[must_use]
    pub fn ante_previo(&self, opcion: &str, inicio: &str) -> Resultado {
        let p = &self.valida.peticion;
        if opcion == p.opcion && inicio == p.inicio {
            Resultado::Repetida(self.cita.clone())
        } else {
            Resultado::ClaveReutilizada
        }
    }
}

/// El estado HTTP y el cuerpo de cada resultado (el `switch` de `POST /reservas`).
#[must_use]
pub fn respuesta(resultado: &Resultado) -> (u16, Value) {
    match resultado {
        Resultado::Verificacion => (403, json!({"codigo": "verificacion"})),
        Resultado::HoraOcupada => (409, json!({"codigo": "hora-ocupada", "mensaje": MENSAJE_HORA_OCUPADA})),
        Resultado::ClaveReutilizada => (400, json!({"codigo": "peticion-invalida", "campo": "clave"})),
        Resultado::Creada(cita) | Resultado::Repetida(cita) => (201, json!({"cita": cita})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validacion::validar_reserva;

    fn preparada() -> Preparada {
        let valida = validar_reserva(&json!({
            "opcion": "manicura-rusa-m",
            "inicio": "2026-11-03T09:00:00.000Z",
            "nombre": "Ana",
            "telefono": "611 22 33 44",
            "email": "ana@mail.es",
            "clave": "0b9c7a4e-1f2d-4c3b-8a5e-6d7f8091a2b3",
            "turnstile": "tok",
        }))
        .unwrap();
        Preparada::new(valida).unwrap()
    }

    #[test]
    fn el_id_es_cita_mas_la_clave_sin_guiones() {
        assert_eq!(
            id_evento("0b9c7a4e-1f2d-4c3b-8a5e-6d7f8091a2b3"),
            "cita0b9c7a4e1f2d4c3b8a5e6d7f8091a2b3"
        );
        assert_eq!(preparada().id, "cita0b9c7a4e1f2d4c3b8a5e6d7f8091a2b3");
    }

    #[test]
    fn el_fin_suma_los_minutos_de_la_opcion() {
        let p = preparada();
        assert_eq!(
            p.cita,
            Cita {
                opcion: "manicura-rusa-m".into(),
                inicio: "2026-11-03T09:00:00.000Z".into(),
                fin: "2026-11-03T10:00:00.000Z".into(),
            }
        );
        assert_eq!(p.datos().minutos, 60);
        assert_eq!(p.datos().nombre, "Ana");
    }

    #[test]
    fn un_evento_previo_igual_es_repetida_y_otro_es_clave_reutilizada() {
        let p = preparada();
        assert_eq!(
            p.ante_previo("manicura-rusa-m", "2026-11-03T09:00:00.000Z"),
            Resultado::Repetida(p.cita.clone())
        );
        assert_eq!(
            p.ante_previo("manicura-rusa-s", "2026-11-03T09:00:00.000Z"),
            Resultado::ClaveReutilizada
        );
        assert_eq!(
            p.ante_previo("manicura-rusa-m", "2026-11-03T10:00:00.000Z"),
            Resultado::ClaveReutilizada
        );
    }

    #[test]
    fn cada_resultado_tiene_su_respuesta() {
        let cita = preparada().cita;
        let cuerpo_cita = json!({"cita": {"opcion": "manicura-rusa-m", "inicio": "2026-11-03T09:00:00.000Z", "fin": "2026-11-03T10:00:00.000Z"}});
        assert_eq!(respuesta(&Resultado::Creada(cita.clone())), (201, cuerpo_cita.clone()));
        assert_eq!(respuesta(&Resultado::Repetida(cita)), (201, cuerpo_cita));
        assert_eq!(
            respuesta(&Resultado::Verificacion),
            (403, json!({"codigo": "verificacion"}))
        );
        assert_eq!(
            respuesta(&Resultado::HoraOcupada),
            (
                409,
                json!({"codigo": "hora-ocupada", "mensaje": "Esa hora acaba de ocuparse. Elige otra, por favor."})
            )
        );
        assert_eq!(
            respuesta(&Resultado::ClaveReutilizada),
            (400, json!({"codigo": "peticion-invalida", "campo": "clave"}))
        );
    }

    #[test]
    fn el_503_da_el_telefono_del_salon() {
        assert_eq!(
            cuerpo_servicio_no_disponible(),
            json!({
                "codigo": "servicio-no-disponible",
                "mensaje": "No hemos podido completar la reserva. Inténtalo de nuevo o llámanos al 625 22 33 66."
            })
        );
    }
}
