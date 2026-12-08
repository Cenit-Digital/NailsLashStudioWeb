//! Los datos del salón que usa el backend (nombre, dirección, teléfono y horario), incrustados desde `datos/negocio.json`,
//! que se genera de `src/lib/site.ts` (la fuente única del NAP en la web).

use std::sync::OnceLock;

use serde::Deserialize;

/// La dirección estructurada del salón.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Direccion {
    pub centro_comercial: String,
    pub via: String,
    pub local: String,
    pub planta: String,
    pub codigo_postal: String,
    pub localidad: String,
}

/// El horario semanal como dato (`10:00-20:00` o `cerrado`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HorarioTexto {
    pub lunes_a_viernes: String,
    pub sabado: String,
    pub domingo: String,
}

/// Nombre, dirección, teléfono legible y horario.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Negocio {
    pub nombre: String,
    pub direccion: Direccion,
    pub telefono: String,
    pub horario: HorarioTexto,
}

const DATOS: &str = include_str!("../datos/negocio.json");

/// Los datos del salón. El JSON se incrusta al compilar; si no se pudiera leer quedaría vacío y los tests de los textos
/// (que esperan el nombre y el teléfono reales) lo delatarían.
#[must_use]
pub fn negocio() -> &'static Negocio {
    static NEGOCIO: OnceLock<Negocio> = OnceLock::new();
    NEGOCIO.get_or_init(|| serde_json::from_str(DATOS).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_el_nap_de_la_web() {
        let n = negocio();
        assert_eq!(n.nombre, "Nails Lash Studio");
        assert_eq!(n.telefono, "625 22 33 66");
        assert_eq!(n.direccion.codigo_postal, "28232");
        assert_eq!(n.horario.domingo, "cerrado");
    }
}
