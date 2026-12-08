//! El horario del salón como dato con lógica pura (port de la parte de `src/lib/horario.ts` que usa la disponibilidad):
//! franjas semiabiertas `[abre, cierra)` en minutos desde medianoche, hora de pared de Madrid.

use std::sync::OnceLock;

use jiff::civil::Weekday;

use crate::negocio::negocio;

/// Una franja abierta, en minutos desde medianoche: `[abre, cierra)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Franja {
    pub abre: u32,
    pub cierra: u32,
}

/// Las franjas de cada día de la semana (sin franjas = cerrado).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HorarioSemanal {
    pub lunes: Vec<Franja>,
    pub martes: Vec<Franja>,
    pub miercoles: Vec<Franja>,
    pub jueves: Vec<Franja>,
    pub viernes: Vec<Franja>,
    pub sabado: Vec<Franja>,
    pub domingo: Vec<Franja>,
}

impl HorarioSemanal {
    /// Las franjas de un día de la semana.
    #[must_use]
    pub fn de(&self, dia: Weekday) -> &[Franja] {
        match dia {
            Weekday::Monday => &self.lunes,
            Weekday::Tuesday => &self.martes,
            Weekday::Wednesday => &self.miercoles,
            Weekday::Thursday => &self.jueves,
            Weekday::Friday => &self.viernes,
            Weekday::Saturday => &self.sabado,
            Weekday::Sunday => &self.domingo,
        }
    }
}

/// Un cambio de horario para una fecha concreta (`YYYY-MM-DD` de Madrid); `franjas` vacío = cerrado ese día.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excepcion {
    pub fecha: String,
    pub franjas: Vec<Franja>,
}

/// `"10:00"` → 600. Lo que no se entienda cuenta como 0.
#[must_use]
pub fn a_minutos(hhmm: &str) -> u32 {
    let (hora, minuto) = hhmm.split_once(':').unwrap_or((hhmm, "0"));
    hora.trim().parse::<u32>().unwrap_or(0) * 60 + minuto.trim().parse::<u32>().unwrap_or(0)
}

/// `"10:00-20:00"` → una franja; `"cerrado"` → ninguna.
#[must_use]
pub fn parsear_franjas(texto: &str) -> Vec<Franja> {
    if texto == "cerrado" {
        return Vec::new();
    }
    let (abre, cierra) = texto.split_once('-').unwrap_or((texto, texto));
    vec![Franja {
        abre: a_minutos(abre),
        cierra: a_minutos(cierra),
    }]
}

/// El horario semanal del salón, derivado del dato de `site.ts` (L-V comparten franja).
#[must_use]
pub fn horario_semanal() -> &'static HorarioSemanal {
    static HORARIO: OnceLock<HorarioSemanal> = OnceLock::new();
    HORARIO.get_or_init(|| {
        let horario = &negocio().horario;
        let laborable = parsear_franjas(&horario.lunes_a_viernes);
        HorarioSemanal {
            lunes: laborable.clone(),
            martes: laborable.clone(),
            miercoles: laborable.clone(),
            jueves: laborable.clone(),
            viernes: laborable,
            sabado: parsear_franjas(&horario.sabado),
            domingo: parsear_franjas(&horario.domingo),
        }
    })
}

/// Las excepciones globales: vacías, como `EXCEPCIONES` en la web (D5: no se inventan festivos).
#[must_use]
pub fn excepciones() -> &'static [Excepcion] {
    &[]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutos_de_una_hora() {
        assert_eq!(a_minutos("10:00"), 600);
        assert_eq!(a_minutos("13:59"), 839);
        assert_eq!(a_minutos("20:00"), 1200);
    }

    #[test]
    fn franjas_de_un_texto() {
        assert_eq!(parsear_franjas("10:00-14:00"), vec![Franja { abre: 600, cierra: 840 }]);
        assert_eq!(parsear_franjas("cerrado"), Vec::new());
    }

    #[test]
    fn el_horario_real_del_salon() {
        let h = horario_semanal();
        assert_eq!(
            h.de(Weekday::Monday),
            [Franja {
                abre: 600,
                cierra: 1200
            }]
        );
        assert_eq!(
            h.de(Weekday::Friday),
            [Franja {
                abre: 600,
                cierra: 1200
            }]
        );
        assert_eq!(h.de(Weekday::Saturday), [Franja { abre: 600, cierra: 840 }]);
        assert_eq!(h.de(Weekday::Sunday).len(), 0);
        assert_eq!(excepciones().len(), 0);
    }
}
