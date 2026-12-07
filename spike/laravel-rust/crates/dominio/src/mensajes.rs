//! Los textos que genera el backend (port de `api/src/mensajes.ts`): el título del evento (@s20) y los emails a la
//! clienta y al salón (@s21). Puros: sin red ni reloj. Fechas y horas, siempre en Madrid.

use jiff::Timestamp;
use jiff::civil::Weekday;

use crate::catalogo::{OpcionEncontrada, duracion_legible};
use crate::negocio::negocio;
use crate::tiempo::{en_madrid, fecha_de_pared, texto_fecha};

/// Lo que se cuenta de una cita.
#[derive(Debug, Clone, Copy)]
pub struct DatosCita<'a> {
    pub encontrada: OpcionEncontrada<'a>,
    /// `[inicio, fin)`.
    pub inicio: Timestamp,
    pub fin: Timestamp,
    pub minutos: u32,
    pub nombre: &'a str,
    pub telefono: &'a str,
    pub email: &'a str,
}

/// Un email de texto plano.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correo {
    pub asunto: String,
    pub texto: String,
}

fn dia_semana(dia: Weekday) -> &'static str {
    match dia {
        Weekday::Monday => "lunes",
        Weekday::Tuesday => "martes",
        Weekday::Wednesday => "miércoles",
        Weekday::Thursday => "jueves",
        Weekday::Friday => "viernes",
        Weekday::Saturday => "sábado",
        Weekday::Sunday => "domingo",
    }
}

fn mes(numero: i8) -> &'static str {
    match numero {
        1 => "enero",
        2 => "febrero",
        3 => "marzo",
        4 => "abril",
        5 => "mayo",
        6 => "junio",
        7 => "julio",
        8 => "agosto",
        9 => "septiembre",
        10 => "octubre",
        11 => "noviembre",
        _ => "diciembre",
    }
}

/// «martes 3 de noviembre», como `Intl.DateTimeFormat('es-ES', {weekday:'long', day:'numeric', month:'long'})`.
fn dia_legible(instante: Timestamp) -> String {
    let fecha = en_madrid(instante).date();
    format!(
        "{} {} de {}",
        dia_semana(fecha.weekday()),
        fecha.day(),
        mes(fecha.month())
    )
}

/// «10:00» en Madrid.
fn hora_legible(instante: Timestamp) -> String {
    let hora = en_madrid(instante).time();
    format!("{:02}:{:02}", hora.hour(), hora.minute())
}

/// La fecha de pared `YYYY-MM-DD` de Madrid de un instante (la clave del bloqueo por día).
#[must_use]
pub fn fecha_madrid(instante: Timestamp) -> String {
    texto_fecha(fecha_de_pared(instante))
}

fn servicio(cita: &DatosCita<'_>) -> String {
    let e = cita.encontrada;
    format!(
        "{} · {} ({})",
        e.categoria.nombre, e.subservicio.nombre, e.opcion.etiqueta
    )
}

fn precio(cita: &DatosCita<'_>) -> String {
    cita.encontrada.opcion.precio.map_or_else(
        || "a consultar en el salón".to_owned(),
        |euros| format!("{euros} € (orientativo)"),
    )
}

fn resumen(cita: &DatosCita<'_>) -> [String; 4] {
    [
        format!("Servicio: {}", servicio(cita)),
        format!("Día: {}", dia_legible(cita.inicio)),
        format!(
            "Hora: de {} a {} ({})",
            hora_legible(cita.inicio),
            hora_legible(cita.fin),
            duracion_legible(cita.minutos)
        ),
        format!("Precio: {}", precio(cita)),
    ]
}

/// «Manicura · Manicura Completa … (Uña Mediana) — Ana» (@s20).
#[must_use]
pub fn titulo_evento(cita: &DatosCita<'_>) -> String {
    format!("{} — {}", servicio(cita), cita.nombre)
}

/// La descripción del evento: lo que el salón necesita ver en la tablet.
#[must_use]
pub fn descripcion_evento(cita: &DatosCita<'_>) -> String {
    [
        "Reserva hecha en la web.".to_owned(),
        format!("Clienta: {}", cita.nombre),
        format!("Teléfono: {}", cita.telefono),
        format!("Email: {}", cita.email),
        format!("Duración: {}", duracion_legible(cita.minutos)),
        format!("Precio: {}", precio(cita)),
    ]
    .join("\n")
}

/// El email de confirmación a la clienta (@s21).
#[must_use]
pub fn email_clienta(cita: &DatosCita<'_>) -> Correo {
    let n = negocio();
    let d = &n.direccion;
    let direccion = format!(
        "{}, {}, {}, {}, {} {}",
        d.centro_comercial, d.via, d.local, d.planta, d.codigo_postal, d.localidad
    );
    let mut lineas = vec![
        format!("Hola, {}:", cita.nombre),
        String::new(),
        format!("Tu cita en {} está confirmada.", n.nombre),
        String::new(),
    ];
    lineas.extend(resumen(cita));
    lineas.extend([
        format!("Dirección: {direccion}"),
        String::new(),
        format!(
            "Si necesitas cancelar o cambiar la cita, llama al salón: {}.",
            n.telefono
        ),
        String::new(),
        n.nombre.clone(),
    ]);
    Correo {
        asunto: format!(
            "Cita confirmada: {} a las {}",
            dia_legible(cita.inicio),
            hora_legible(cita.inicio)
        ),
        texto: lineas.join("\n"),
    }
}

/// El aviso al salón de una cita nueva (@s21).
#[must_use]
pub fn email_salon(cita: &DatosCita<'_>) -> Correo {
    let mut lineas = vec!["Nueva cita reservada en la web.".to_owned(), String::new()];
    lineas.extend(resumen(cita));
    lineas.extend([
        String::new(),
        format!("Clienta: {}", cita.nombre),
        format!("Teléfono: {}", cita.telefono),
        format!("Email: {}", cita.email),
        String::new(),
        "La cita ya está en el calendario.".to_owned(),
    ]);
    Correo {
        asunto: format!(
            "Nueva cita web: {}, {} a las {}",
            cita.nombre,
            dia_legible(cita.inicio),
            hora_legible(cita.inicio)
        ),
        texto: lineas.join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogo::{Opcion, buscar_opcion, catalogo};
    use crate::tiempo::instante;

    fn cita() -> DatosCita<'static> {
        DatosCita {
            encontrada: buscar_opcion("manicura-rusa-m", catalogo()).unwrap(),
            inicio: instante("2026-11-03T09:00:00.000Z").unwrap(),
            fin: instante("2026-11-03T10:00:00.000Z").unwrap(),
            minutos: 60,
            nombre: "Ana",
            telefono: "611 22 33 44",
            email: "ana@mail.es",
        }
    }

    #[test]
    fn s20_titulo() {
        assert_eq!(
            titulo_evento(&cita()),
            "Manicura · Manicura Completa con Base Proteínica (Técnica Rusa) (Uña Mediana) — Ana"
        );
    }

    #[test]
    fn fecha_madrid_de_un_instante_utc() {
        assert_eq!(
            fecha_madrid(instante("2026-11-03T09:00:00.000Z").unwrap()),
            "2026-11-03"
        );
        assert_eq!(
            fecha_madrid(instante("2026-11-02T23:30:00.000Z").unwrap()),
            "2026-11-03"
        );
    }

    #[test]
    fn descripcion_con_contacto_y_reserva() {
        assert_eq!(
            descripcion_evento(&cita()),
            [
                "Reserva hecha en la web.",
                "Clienta: Ana",
                "Teléfono: 611 22 33 44",
                "Email: ana@mail.es",
                "Duración: 1 h",
                "Precio: 29 € (orientativo)",
            ]
            .join("\n")
        );
    }

    #[test]
    fn una_opcion_sin_precio_dice_a_consultar() {
        let base = cita();
        let sin_precio = Opcion {
            precio: None,
            ..base.encontrada.opcion.clone()
        };
        let mut encontrada = base.encontrada;
        encontrada.opcion = &sin_precio;
        let cita = DatosCita { encontrada, ..base };
        assert!(descripcion_evento(&cita).contains("Precio: a consultar en el salón"));
    }

    #[test]
    fn s21_email_a_la_clienta() {
        assert_eq!(
            email_clienta(&cita()),
            Correo {
                asunto: "Cita confirmada: martes 3 de noviembre a las 10:00".into(),
                texto: [
                    "Hola, Ana:",
                    "",
                    "Tu cita en Nails Lash Studio está confirmada.",
                    "",
                    "Servicio: Manicura · Manicura Completa con Base Proteínica (Técnica Rusa) (Uña Mediana)",
                    "Día: martes 3 de noviembre",
                    "Hora: de 10:00 a 11:00 (1 h)",
                    "Precio: 29 € (orientativo)",
                    "Dirección: C.C. El Zoco, Av. de Atenas 75, Local 41, Planta 0, 28232 Las Rozas de Madrid",
                    "",
                    "Si necesitas cancelar o cambiar la cita, llama al salón: 625 22 33 66.",
                    "",
                    "Nails Lash Studio",
                ]
                .join("\n"),
            }
        );
    }

    #[test]
    fn en_verano_tambien_usa_la_hora_de_madrid() {
        let verano = DatosCita {
            inicio: instante("2026-07-04T08:30:00.000Z").unwrap(),
            fin: instante("2026-07-04T09:15:00.000Z").unwrap(),
            minutos: 45,
            ..cita()
        };
        let correo = email_clienta(&verano);
        assert_eq!(correo.asunto, "Cita confirmada: sábado 4 de julio a las 10:30");
        assert!(correo.texto.contains("Hora: de 10:30 a 11:15 (45 min)"));
    }

    #[test]
    fn s21_email_al_salon() {
        assert_eq!(
            email_salon(&cita()),
            Correo {
                asunto: "Nueva cita web: Ana, martes 3 de noviembre a las 10:00".into(),
                texto: [
                    "Nueva cita reservada en la web.",
                    "",
                    "Servicio: Manicura · Manicura Completa con Base Proteínica (Técnica Rusa) (Uña Mediana)",
                    "Día: martes 3 de noviembre",
                    "Hora: de 10:00 a 11:00 (1 h)",
                    "Precio: 29 € (orientativo)",
                    "",
                    "Clienta: Ana",
                    "Teléfono: 611 22 33 44",
                    "Email: ana@mail.es",
                    "",
                    "La cita ya está en el calendario.",
                ]
                .join("\n"),
            }
        );
    }

    #[test]
    fn todos_los_meses_y_dias_en_castellano() {
        let meses: Vec<&str> = (1..=12).map(mes).collect();
        assert_eq!(
            meses,
            [
                "enero",
                "febrero",
                "marzo",
                "abril",
                "mayo",
                "junio",
                "julio",
                "agosto",
                "septiembre",
                "octubre",
                "noviembre",
                "diciembre"
            ]
        );
        let dias: Vec<&str> = [
            Weekday::Monday,
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
            Weekday::Saturday,
            Weekday::Sunday,
        ]
        .into_iter()
        .map(dia_semana)
        .collect();
        assert_eq!(
            dias,
            ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"]
        );
    }
}
