//! La disponibilidad como lógica pura (port de `src/lib/citas/disponibilidad.ts`). Contrato:
//! `features/reserva_citas.feature` (@s11-@s16 y el cálculo de @s22/@s23).
//!
//! Reloj inyectado (`ahora`). Las fechas son de pared en Europe/Madrid (`YYYY-MM-DD`) y los instantes, ISO en UTC.

use jiff::civil::Date;
use jiff::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::horario::{Excepcion, Franja, HorarioSemanal, excepciones, horario_semanal};
use crate::tiempo::{
    MS_POR_MINUTO, desde_ms, desfase_madrid, fecha, fecha_de_pared, instante, iso_utc, medianoche_utc, texto_fecha,
};

const DIAS_RESERVABLES: i32 = 30;
const ANTELACION_MINUTOS: i64 = 120;
const PASO_MINUTOS: u32 = 30;
const PASOS_POR_DIA: u32 = 48;

/// Un periodo ocupado, tal como lo da `calendars[id].busy` de `freeBusy.query` (ISO con desfase).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeriodoOcupado {
    pub start: String,
    pub end: String,
}

/// Lo ocupado de un calendario de trabajadora.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarioOcupado {
    pub id: String,
    pub busy: Vec<PeriodoOcupado>,
}

/// Qué se consulta: el reloj del servidor, la duración y los calendarios en orden de preferencia.
#[derive(Debug, Clone, Copy)]
pub struct Consulta<'a> {
    pub ahora: Timestamp,
    /// Duración del servicio: los `minutos` de una opción reservable del catálogo.
    pub minutos: u32,
    /// En orden de preferencia: «la primera libre» es la primera.
    pub calendarios: &'a [CalendarioOcupado],
    pub horario_semanal: &'a HorarioSemanal,
    pub excepciones: &'a [Excepcion],
}

impl<'a> Consulta<'a> {
    /// Una consulta con el horario real del salón y sus excepciones.
    #[must_use]
    pub fn new(ahora: Timestamp, minutos: u32, calendarios: &'a [CalendarioOcupado]) -> Self {
        Self {
            ahora,
            minutos,
            calendarios,
            horario_semanal: horario_semanal(),
            excepciones: excepciones(),
        }
    }
}

/// El estado de un día de la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EstadoDia {
    Disponible,
    Cerrado,
    Completo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiaReservable {
    pub fecha: String,
    pub estado: EstadoDia,
}

/// Una hora ofrecida: `hora` de Madrid («HH:MM») e instantes ISO UTC del intervalo semiabierto `[inicio, fin)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hueco {
    pub hora: String,
    pub inicio: String,
    pub fin: String,
}

struct HuecoInterno {
    hueco: Hueco,
    ms: i64,
    /// Ids de los calendarios libres en todo el hueco, en el orden de la consulta.
    libres: Vec<String>,
}

/// De hoy (en Madrid) a hoy + 29, ambos incluidos.
fn fechas_reservables(ahora: Timestamp) -> Vec<Date> {
    let hoy = fecha_de_pared(ahora);
    (0..DIAS_RESERVABLES)
        .filter_map(|i| hoy.checked_add(i.days()).ok())
        .collect()
}

/// Las franjas de una fecha: primero las excepciones (festivos), luego el horario semanal.
fn franjas_de<'a>(dia: Date, consulta: &Consulta<'a>) -> &'a [Franja] {
    let texto = texto_fecha(dia);
    consulta
        .excepciones
        .iter()
        .find(|e| e.fecha == texto)
        .map_or_else(|| consulta.horario_semanal.de(dia.weekday()), |e| e.franjas.as_slice())
}

/// Un periodo ocupado en milisegundos (inicio, fin); `None` si la fecha de Google no se pudo leer.
type Periodo = (Option<i64>, Option<i64>);

/// Un periodo ocupado ilegible ocupa (fallo cerrado): `None` nunca deja libre.
fn libre(periodo: Periodo, inicio: i64, fin: i64) -> bool {
    periodo.1.is_some_and(|f| f <= inicio) || periodo.0.is_some_and(|i| i >= fin)
}

/// Los huecos de una fecha con sus calendarios libres: medias horas en punto, el servicio entero dentro de una franja,
/// con la antelación (inclusiva) y alguna trabajadora libre en todo `[inicio, fin)`.
fn huecos_del_dia(dia: Date, consulta: &Consulta<'_>) -> Vec<HuecoInterno> {
    if !fechas_reservables(consulta.ahora).contains(&dia) {
        return Vec::new();
    }

    let franjas = franjas_de(dia, consulta);
    let medianoche = medianoche_utc(dia);
    // El desfase de ESE día medido a las 12:00Z: el cambio de hora es a la 01:00Z, así que a mediodía ya rige el desfase
    // con el que abre el salón, también el día del cambio.
    let desfase = desfase_madrid(medianoche + 12 * 60 * MS_POR_MINUTO);
    let limite = consulta.ahora.as_millisecond() + ANTELACION_MINUTOS * MS_POR_MINUTO;
    let minutos = consulta.minutos;
    let ocupados: Vec<(&str, Vec<Periodo>)> = consulta
        .calendarios
        .iter()
        .map(|c| {
            let periodos = c
                .busy
                .iter()
                .map(|b| {
                    (
                        instante(&b.start).map(Timestamp::as_millisecond),
                        instante(&b.end).map(Timestamp::as_millisecond),
                    )
                })
                .collect();
            (c.id.as_str(), periodos)
        })
        .collect();

    (0..PASOS_POR_DIA)
        .map(|i| i * PASO_MINUTOS)
        .filter(|t| franjas.iter().any(|f| f.abre <= *t && t + minutos <= f.cierra))
        .filter_map(|t| {
            let inicio = medianoche + i64::from(t) * MS_POR_MINUTO - desfase;
            let fin = inicio + i64::from(minutos) * MS_POR_MINUTO;
            let libres = ocupados
                .iter()
                .filter(|(_, periodos)| periodos.iter().all(|p| libre(*p, inicio, fin)))
                .map(|(id, _)| (*id).to_owned())
                .collect();
            Some(HuecoInterno {
                hueco: Hueco {
                    hora: format!("{:02}:{:02}", t / 60, t % 60),
                    inicio: iso_utc(desde_ms(inicio)?),
                    fin: iso_utc(desde_ms(fin)?),
                },
                ms: inicio,
                libres,
            })
        })
        .filter(|h| h.ms >= limite && !h.libres.is_empty())
        .collect()
}

/// Los 30 días reservables con su estado: sin franjas «cerrado»; con franjas y sin hueco «completo».
#[must_use]
pub fn dias_reservables(consulta: &Consulta<'_>) -> Vec<DiaReservable> {
    fechas_reservables(consulta.ahora)
        .into_iter()
        .map(|dia| {
            let estado = if franjas_de(dia, consulta).is_empty() {
                EstadoDia::Cerrado
            } else if huecos_del_dia(dia, consulta).is_empty() {
                EstadoDia::Completo
            } else {
                EstadoDia::Disponible
            };
            DiaReservable {
                fecha: texto_fecha(dia),
                estado,
            }
        })
        .collect()
}

/// Las horas ofrecidas de una fecha `YYYY-MM-DD` de Madrid; vacío fuera de los 30 días.
#[must_use]
pub fn horas_disponibles(dia: &str, consulta: &Consulta<'_>) -> Vec<Hueco> {
    fecha(dia).map_or_else(Vec::new, |dia| {
        huecos_del_dia(dia, consulta).into_iter().map(|h| h.hueco).collect()
    })
}

/// La trabajadora a la que asignar un inicio pedido: la primera libre, si ese inicio es EXACTAMENTE el `inicio` de una
/// de las horas ofrecidas AHORA; `None` si no (ocupada, fuera de horario o de la ventana, sin antelación o escrito de
/// otra forma).
#[must_use]
pub fn trabajadora_para_hueco(inicio: &str, consulta: &Consulta<'_>) -> Option<String> {
    let dia = fecha_de_pared(instante(inicio)?);
    huecos_del_dia(dia, consulta)
        .into_iter()
        .find(|h| h.hueco.inicio == inicio)
        .and_then(|h| h.libres.into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    // ANTI-TAUTOLOGÍA: instantes anclados a mano en UTC (noviembre de 2026 es CET, +01:00). Noviembre de 2026: lunes 2,
    // martes 3, miércoles 4, jueves 5, sábado 7, domingo 8.

    fn t(texto: &str) -> Timestamp {
        instante(texto).unwrap()
    }

    /// Lunes 2-nov-2026 a las 09:00 de Madrid.
    fn lunes_9h() -> Timestamp {
        t("2026-11-02T08:00:00Z")
    }

    fn cal(id: &str, busy: &[(&str, &str)]) -> CalendarioOcupado {
        CalendarioOcupado {
            id: id.to_owned(),
            busy: busy
                .iter()
                .map(|(s, e)| PeriodoOcupado {
                    start: (*s).to_owned(),
                    end: (*e).to_owned(),
                })
                .collect(),
        }
    }

    fn libre_t1() -> Vec<CalendarioOcupado> {
        vec![cal("t1", &[])]
    }

    fn horas(dia: &str, consulta: &Consulta<'_>) -> Vec<String> {
        horas_disponibles(dia, consulta).into_iter().map(|h| h.hora).collect()
    }

    fn dia(fecha: &str, estado: EstadoDia) -> DiaReservable {
        DiaReservable {
            fecha: fecha.to_owned(),
            estado,
        }
    }

    fn hueco(hora: &str, inicio: &str, fin: &str) -> Hueco {
        Hueco {
            hora: hora.to_owned(),
            inicio: inicio.to_owned(),
            fin: fin.to_owned(),
        }
    }

    use EstadoDia::{Cerrado, Completo, Disponible};

    #[test]
    fn s11_a_las_2330z_del_lunes_2_ya_es_martes_3_en_madrid() {
        let calendarios = libre_t1();
        let dias = dias_reservables(&Consulta::new(t("2026-11-02T23:30:00Z"), 60, &calendarios));
        let esperado: Vec<DiaReservable> = [
            ("2026-11-03", Disponible),
            ("2026-11-04", Disponible),
            ("2026-11-05", Disponible),
            ("2026-11-06", Disponible),
            ("2026-11-07", Disponible),
            ("2026-11-08", Cerrado),
            ("2026-11-09", Disponible),
            ("2026-11-10", Disponible),
            ("2026-11-11", Disponible),
            ("2026-11-12", Disponible),
            ("2026-11-13", Disponible),
            ("2026-11-14", Disponible),
            ("2026-11-15", Cerrado),
            ("2026-11-16", Disponible),
            ("2026-11-17", Disponible),
            ("2026-11-18", Disponible),
            ("2026-11-19", Disponible),
            ("2026-11-20", Disponible),
            ("2026-11-21", Disponible),
            ("2026-11-22", Cerrado),
            ("2026-11-23", Disponible),
            ("2026-11-24", Disponible),
            ("2026-11-25", Disponible),
            ("2026-11-26", Disponible),
            ("2026-11-27", Disponible),
            ("2026-11-28", Disponible),
            ("2026-11-29", Cerrado),
            ("2026-11-30", Disponible),
            ("2026-12-01", Disponible),
            ("2026-12-02", Disponible),
        ]
        .into_iter()
        .map(|(f, e)| dia(f, e))
        .collect();
        assert_eq!(dias, esperado);
    }

    #[test]
    fn s11_con_la_unica_trabajadora_ocupada_todo_el_miercoles_sale_completo() {
        let calendarios = vec![cal("t1", &[("2026-11-04T09:00:00Z", "2026-11-04T19:00:00Z")])];
        let dias = dias_reservables(&Consulta::new(lunes_9h(), 60, &calendarios));
        assert_eq!(
            dias[1..4],
            [
                dia("2026-11-03", Disponible),
                dia("2026-11-04", Completo),
                dia("2026-11-05", Disponible)
            ]
        );
    }

    #[test]
    fn s11_si_la_otra_trabajadora_esta_libre_sigue_disponible() {
        let calendarios = vec![
            cal("t1", &[("2026-11-04T09:00:00Z", "2026-11-04T19:00:00Z")]),
            cal("t2", &[]),
        ];
        let dias = dias_reservables(&Consulta::new(lunes_9h(), 60, &calendarios));
        assert_eq!(dias[2], dia("2026-11-04", Disponible));
    }

    #[test]
    fn s11_un_servicio_mas_largo_que_el_sabado_lo_deja_completo_no_cerrado() {
        let calendarios = libre_t1();
        let dias = dias_reservables(&Consulta::new(lunes_9h(), 300, &calendarios));
        assert_eq!(dias[5], dia("2026-11-07", Completo));
    }

    #[test]
    fn s11_hoy_a_las_19_ya_no_queda_hora_con_antelacion() {
        let calendarios = libre_t1();
        let dias = dias_reservables(&Consulta::new(t("2026-11-02T18:00:00Z"), 60, &calendarios));
        assert_eq!(dias[0], dia("2026-11-02", Completo));
    }

    #[test]
    fn s11_un_festivo_sin_franjas_sale_cerrado() {
        let calendarios = libre_t1();
        let festivo = [Excepcion {
            fecha: "2026-11-05".into(),
            franjas: vec![],
        }];
        let consulta = Consulta {
            excepciones: &festivo,
            ..Consulta::new(lunes_9h(), 60, &calendarios)
        };
        assert_eq!(
            dias_reservables(&consulta)[2..5],
            [
                dia("2026-11-04", Disponible),
                dia("2026-11-05", Cerrado),
                dia("2026-11-06", Disponible)
            ]
        );
    }

    #[test]
    fn s11_una_excepcion_que_abre_un_domingo_ofrece_sus_horas() {
        let calendarios = libre_t1();
        let abre = [Excepcion {
            fecha: "2026-11-08".into(),
            franjas: vec![Franja { abre: 600, cierra: 720 }],
        }];
        let consulta = Consulta {
            excepciones: &abre,
            ..Consulta::new(lunes_9h(), 60, &calendarios)
        };
        assert_eq!(dias_reservables(&consulta)[6], dia("2026-11-08", Disponible));
        assert_eq!(horas("2026-11-08", &consulta), ["10:00", "10:30", "11:00"]);
    }

    #[test]
    fn s11_sin_excepciones_rige_el_horario_real() {
        let calendarios = libre_t1();
        assert_eq!(
            horas("2026-11-08", &Consulta::new(lunes_9h(), 60, &calendarios)).len(),
            0
        );
        assert_eq!(
            horas("2026-11-07", &Consulta::new(lunes_9h(), 240, &calendarios)),
            ["10:00"]
        );
    }

    #[test]
    fn s11_el_desfase_es_el_del_dia_pedido() {
        let calendarios = libre_t1();
        let primera = horas_disponibles(
            "2026-03-30",
            &Consulta::new(t("2026-03-20T09:00:00Z"), 60, &calendarios),
        );
        assert_eq!(
            primera[0],
            hueco("10:00", "2026-03-30T08:00:00.000Z", "2026-03-30T09:00:00.000Z")
        );
    }

    fn abre_domingo<'a>(f: &str, calendarios: &'a [CalendarioOcupado], abre: &'a [Excepcion]) -> Consulta<'a> {
        Consulta {
            excepciones: abre,
            ..Consulta::new(t(&format!("{f}T00:30:00Z")), 60, calendarios)
        }
    }

    #[test]
    fn s11_domingo_del_cambio_a_cest() {
        let calendarios = libre_t1();
        let abre = [Excepcion {
            fecha: "2026-03-29".into(),
            franjas: vec![Franja { abre: 600, cierra: 720 }],
        }];
        assert_eq!(
            horas_disponibles("2026-03-29", &abre_domingo("2026-03-29", &calendarios, &abre))[0],
            hueco("10:00", "2026-03-29T08:00:00.000Z", "2026-03-29T09:00:00.000Z")
        );
    }

    #[test]
    fn s11_domingo_del_cambio_a_cet() {
        let calendarios = libre_t1();
        let abre = [Excepcion {
            fecha: "2026-10-25".into(),
            franjas: vec![Franja { abre: 600, cierra: 720 }],
        }];
        assert_eq!(
            horas_disponibles("2026-10-25", &abre_domingo("2026-10-25", &calendarios, &abre))[0],
            hueco("10:00", "2026-10-25T09:00:00.000Z", "2026-10-25T10:00:00.000Z")
        );
    }

    fn partido_jueves() -> Vec<CalendarioOcupado> {
        vec![cal(
            "t1",
            &[
                ("2026-11-05T09:00:00Z", "2026-11-05T12:00:00Z"),
                ("2026-11-05T13:00:00Z", "2026-11-05T19:00:00Z"),
            ],
        )]
    }

    #[test]
    fn s12_con_un_unico_hueco_el_dia_sale_disponible() {
        let calendarios = partido_jueves();
        assert_eq!(
            dias_reservables(&Consulta::new(lunes_9h(), 60, &calendarios))[3],
            dia("2026-11-05", Disponible)
        );
    }

    #[test]
    fn s12_y_su_unica_hora_es_las_13() {
        let calendarios = partido_jueves();
        assert_eq!(
            horas_disponibles("2026-11-05", &Consulta::new(lunes_9h(), 60, &calendarios)),
            [hueco("13:00", "2026-11-05T12:00:00.000Z", "2026-11-05T13:00:00.000Z")]
        );
    }

    const SABADO: [&str; 7] = ["10:00", "10:30", "11:00", "11:30", "12:00", "12:30", "13:00"];

    #[test]
    fn s13_un_sabado_de_60_min_de_10_a_13() {
        let calendarios = libre_t1();
        assert_eq!(
            horas("2026-11-07", &Consulta::new(lunes_9h(), 60, &calendarios)),
            SABADO
        );
    }

    #[test]
    fn s13_un_servicio_de_45_min_puede_empezar_a_las_13() {
        let calendarios = libre_t1();
        assert_eq!(
            horas("2026-11-07", &Consulta::new(lunes_9h(), 45, &calendarios)),
            SABADO
        );
    }

    #[test]
    fn s13_con_jornada_partida_ninguna_hora_cruza_el_mediodia() {
        let calendarios = libre_t1();
        let partida = HorarioSemanal {
            lunes: vec![
                Franja { abre: 600, cierra: 840 },
                Franja {
                    abre: 960,
                    cierra: 1200,
                },
            ],
            ..HorarioSemanal::default()
        };
        let consulta = Consulta {
            horario_semanal: &partida,
            ..Consulta::new(lunes_9h(), 60, &calendarios)
        };
        assert_eq!(
            horas("2026-11-09", &consulta),
            [
                "10:00", "10:30", "11:00", "11:30", "12:00", "12:30", "13:00", "16:00", "16:30", "17:00", "17:30",
                "18:00", "18:30", "19:00"
            ]
        );
    }

    #[test]
    fn s14_lunes_1110_30_min_de_1330_a_1930() {
        let calendarios = libre_t1();
        assert_eq!(
            horas(
                "2026-11-02",
                &Consulta::new(t("2026-11-02T10:10:00Z"), 30, &calendarios)
            ),
            [
                "13:30", "14:00", "14:30", "15:00", "15:30", "16:00", "16:30", "17:00", "17:30", "18:00", "18:30",
                "19:00", "19:30"
            ]
        );
    }

    #[test]
    fn s14_la_antelacion_es_inclusiva() {
        let calendarios = libre_t1();
        assert_eq!(
            horas(
                "2026-11-02",
                &Consulta::new(t("2026-11-02T10:30:00Z"), 30, &calendarios)
            )[0],
            "13:30"
        );
    }

    #[test]
    fn s14_un_minuto_despues_la_primera_es_las_14() {
        let calendarios = libre_t1();
        assert_eq!(
            horas(
                "2026-11-02",
                &Consulta::new(t("2026-11-02T10:31:00Z"), 30, &calendarios)
            )[0],
            "14:00"
        );
    }

    fn dos_ocupadas() -> Vec<CalendarioOcupado> {
        vec![
            cal("t1", &[("2026-11-03T09:00:00Z", "2026-11-03T10:00:00Z")]),
            cal("t2", &[("2026-11-03T09:30:00Z", "2026-11-03T10:30:00Z")]),
        ]
    }

    #[test]
    fn s15_una_hora_vale_si_alguna_trabajadora_esta_libre_toda_la_duracion() {
        let calendarios = dos_ocupadas();
        assert_eq!(
            horas("2026-11-03", &Consulta::new(lunes_9h(), 60, &calendarios)),
            [
                "11:00", "11:30", "12:00", "12:30", "13:00", "13:30", "14:00", "14:30", "15:00", "15:30", "16:00",
                "16:30", "17:00", "17:30", "18:00", "18:30", "19:00"
            ]
        );
    }

    #[test]
    fn s15_a_las_11_la_primera_libre_es_t1() {
        let calendarios = dos_ocupadas();
        let consulta = Consulta::new(lunes_9h(), 60, &calendarios);
        assert_eq!(
            trabajadora_para_hueco("2026-11-03T10:00:00.000Z", &consulta).as_deref(),
            Some("t1")
        );
    }

    #[test]
    fn s15_a_las_12_libres_las_dos_gana_t1() {
        let calendarios = dos_ocupadas();
        let consulta = Consulta::new(lunes_9h(), 60, &calendarios);
        assert_eq!(
            trabajadora_para_hueco("2026-11-03T11:00:00.000Z", &consulta).as_deref(),
            Some("t1")
        );
    }

    #[test]
    fn s15_si_t1_esta_ocupada_va_a_t2() {
        let calendarios = vec![
            cal("t1", &[("2026-11-03T14:00:00Z", "2026-11-03T15:00:00Z")]),
            cal("t2", &[]),
        ];
        let consulta = Consulta::new(lunes_9h(), 60, &calendarios);
        assert_eq!(
            trabajadora_para_hueco("2026-11-03T14:00:00.000Z", &consulta).as_deref(),
            Some("t2")
        );
    }

    const S16: [&str; 14] = [
        "10:00", "10:30", "11:00", "11:30", "12:00", "12:30", "13:00", "13:30", "14:00", "14:30", "15:00", "18:00",
        "18:30", "19:00",
    ];

    fn s16(start: &str, end: &str) -> Vec<String> {
        let calendarios = vec![cal("t1", &[(start, end)])];
        horas("2026-11-03", &Consulta::new(lunes_9h(), 60, &calendarios))
    }

    #[test]
    fn s16_un_ocupado_de_16_a_18_respeta_los_bordes() {
        assert_eq!(s16("2026-11-03T15:00:00Z", "2026-11-03T17:00:00Z"), S16);
    }

    #[test]
    fn s16_con_desfase_mas_1() {
        assert_eq!(s16("2026-11-03T16:00:00+01:00", "2026-11-03T18:00:00+01:00"), S16);
    }

    #[test]
    fn s16_con_desfase_mas_2() {
        assert_eq!(s16("2026-11-03T17:00:00+02:00", "2026-11-03T19:00:00+02:00"), S16);
    }

    #[test]
    fn s16_un_periodo_ilegible_ocupa_todo_el_dia() {
        assert_eq!(s16("ayer", "mañana").len(), 0);
    }

    fn una_ocupada() -> Vec<CalendarioOcupado> {
        vec![cal("t1", &[("2026-11-03T09:00:00Z", "2026-11-03T10:00:00Z")])]
    }

    #[test]
    fn s22_la_hora_pedida_se_revalida_antes_de_asignarla() {
        let calendarios = una_ocupada();
        let c = Consulta::new(lunes_9h(), 60, &calendarios);
        assert_eq!(
            trabajadora_para_hueco("2026-11-03T11:00:00.000Z", &c).as_deref(),
            Some("t1")
        );
        // El mismo instante escrito de otra forma, sin desfase, ocupada, fuera de horario, no en punto, sin antelación
        // o que no es una fecha: ninguno se asigna.
        for inicio in [
            "2026-11-03T12:00:00+01:00",
            "2026-11-03T11:00:00",
            "2026-11-03T09:00:00.000Z",
            "2026-11-07T12:30:00.000Z",
            "2026-11-04T09:15:00.000Z",
            "2026-11-02T09:30:00.000Z",
            "mañana a las diez",
        ] {
            assert_eq!(trabajadora_para_hueco(inicio, &c), None, "{inicio}");
        }
    }

    #[test]
    fn las_horas_solo_existen_dentro_de_los_30_dias() {
        let calendarios = libre_t1();
        let c = Consulta::new(lunes_9h(), 60, &calendarios);
        assert_eq!(horas("2026-12-01", &c)[0], "10:00");
        assert_eq!(horas("2026-12-02", &c).len(), 0);
        assert_eq!(horas("2026-11-01", &c).len(), 0);
        assert_eq!(trabajadora_para_hueco("2026-12-02T09:00:00.000Z", &c), None);
    }
}
