//! Instantes y fechas de pared de Europe/Madrid, con las reglas de `Date` de JavaScript que fija el contrato de la API:
//! los instantes viajan como el ISO UTC canónico de `toISOString` (`2026-11-03T09:00:00.000Z`) y las fechas de pared como
//! `YYYY-MM-DD`.

use std::sync::OnceLock;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};

/// Milisegundos de un minuto.
pub const MS_POR_MINUTO: i64 = 60_000;

/// La zona del salón. La base de zonas va incrustada (`tzdb-bundle-always`), así que la búsqueda no falla; si fallara,
/// los tests de disponibilidad (que esperan CET/CEST) lo delatan en vez de un `expect`.
#[must_use]
pub fn madrid() -> &'static TimeZone {
    static ZONA: OnceLock<TimeZone> = OnceLock::new();
    ZONA.get_or_init(|| TimeZone::get("Europe/Madrid").unwrap_or(TimeZone::UTC))
}

/// El instante de un texto con desfase explícito (`Z` o `±hh:mm`), como `Date.parse` con un ISO completo. Sin desfase
/// devuelve `None`: dependería de la zona del servidor.
#[must_use]
pub fn instante(texto: &str) -> Option<Timestamp> {
    texto.parse::<Timestamp>().ok()
}

/// El instante de `ms` milisegundos desde la época, si está en el rango de `Date`.
#[must_use]
pub fn desde_ms(ms: i64) -> Option<Timestamp> {
    Timestamp::from_millisecond(ms).ok()
}

/// El ISO UTC canónico de `toISOString`: `YYYY-MM-DDTHH:MM:SS.mmmZ`.
#[must_use]
pub fn iso_utc(instante: Timestamp) -> String {
    let utc = instante.to_zoned_datetime(TimeZone::UTC);
    let fecha = utc.datetime();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        fecha.year(),
        fecha.month(),
        fecha.day(),
        fecha.hour(),
        fecha.minute(),
        fecha.second(),
        fecha.subsec_nanosecond() / 1_000_000
    )
}

/// El instante en hora de Madrid.
#[must_use]
pub fn en_madrid(instante: Timestamp) -> ZonedDateTime {
    instante.to_zoned_datetime(madrid().clone())
}

/// La fecha de pared de Madrid de un instante.
#[must_use]
pub fn fecha_de_pared(instante: Timestamp) -> Date {
    en_madrid(instante).date()
}

/// `YYYY-MM-DD` de una fecha civil.
#[must_use]
pub fn texto_fecha(fecha: Date) -> String {
    format!("{:04}-{:02}-{:02}", fecha.year(), fecha.month(), fecha.day())
}

/// La fecha de una cadena `YYYY-MM-DD` exacta (sin nada delante ni detrás); `None` si no es una fecha real.
#[must_use]
pub fn fecha(texto: &str) -> Option<Date> {
    let bytes = texto.as_bytes();
    let forma = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
    if !forma {
        return None;
    }
    let anio = texto[0..4].parse().ok()?;
    let mes = texto[5..7].parse().ok()?;
    let dia = texto[8..10].parse().ok()?;
    Date::new(anio, mes, dia).ok()
}

/// Los milisegundos de la medianoche de `fecha` leída como si fuera UTC (base de la aritmética de días).
#[must_use]
pub fn medianoche_utc(fecha: Date) -> i64 {
    fecha
        .to_zoned_datetime(TimeZone::UTC)
        .map_or(0, |zoned| zoned.timestamp().as_millisecond())
}

/// El desfase de Madrid respecto a UTC, en milisegundos, en el instante `ms`.
#[must_use]
pub fn desfase_madrid(ms: i64) -> i64 {
    desde_ms(ms).map_or(0, |instante| i64::from(madrid().to_offset(instante).seconds()) * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_zona_es_la_de_madrid_y_no_utc() {
        let invierno = instante("2026-11-03T09:00:00Z").unwrap();
        let verano = instante("2026-07-04T08:30:00Z").unwrap();
        assert_eq!(madrid().to_offset(invierno).seconds(), 3600);
        assert_eq!(madrid().to_offset(verano).seconds(), 7200);
    }

    #[test]
    fn iso_utc_es_el_de_to_iso_string() {
        let t = instante("2026-11-03T10:00:00+01:00").unwrap();
        assert_eq!(iso_utc(t), "2026-11-03T09:00:00.000Z");
        let con_ms = desde_ms(1_000_000_000_123).unwrap();
        assert_eq!(iso_utc(con_ms), "2001-09-09T01:46:40.123Z");
        assert_eq!(iso_utc(desde_ms(-1).unwrap()), "1969-12-31T23:59:59.999Z");
    }

    #[test]
    fn sin_desfase_no_hay_instante() {
        assert!(instante("2026-11-03T11:00:00").is_none());
        assert!(instante("mañana a las diez").is_none());
    }

    #[test]
    fn la_fecha_de_pared_es_la_de_madrid() {
        assert_eq!(
            texto_fecha(fecha_de_pared(instante("2026-11-02T23:30:00Z").unwrap())),
            "2026-11-03"
        );
        assert_eq!(
            texto_fecha(fecha_de_pared(instante("2026-11-02T22:59:00Z").unwrap())),
            "2026-11-02"
        );
    }

    #[test]
    fn fecha_exige_la_forma_exacta_y_una_fecha_real() {
        assert_eq!(fecha("2026-11-07").map(texto_fecha).as_deref(), Some("2026-11-07"));
        for mala in [
            "",
            "2026-11-7",
            "x2026-11-07",
            "2026-11-07x",
            "2026-02-30",
            "2026/11/07",
            "2026-1a-07",
        ] {
            assert!(fecha(mala).is_none(), "{mala}");
        }
    }

    #[test]
    fn medianoche_y_desfase() {
        let dia = fecha("2026-11-03").unwrap();
        assert_eq!(
            medianoche_utc(dia),
            instante("2026-11-03T00:00:00Z").unwrap().as_millisecond()
        );
        assert_eq!(desfase_madrid(medianoche_utc(dia)), 3_600_000);
        assert_eq!(
            desfase_madrid(instante("2026-03-30T12:00:00Z").unwrap().as_millisecond()),
            7_200_000
        );
    }
}
