//! El catálogo de citas, categoría → subservicio → opción (port de `src/lib/citas/catalogo.ts`). Los datos se incrustan
//! desde `datos/catalogo.json`, generado de `src/lib/citas/catalogo-datos.ts`.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// Una opción reservable (o no) de un subservicio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opcion {
    pub id: String,
    /// Talla (S, M, L…) cuando la opción la tiene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clave: Option<String>,
    pub etiqueta: String,
    /// Euros con IVA; `None` = «Consultar».
    pub precio: Option<u32>,
    /// Duración; `None` = no se reserva en línea.
    pub minutos: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subservicio {
    pub id: String,
    pub nombre: String,
    pub pregunta: String,
    pub opciones: Vec<Opcion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Categoria {
    pub id: String,
    pub nombre: String,
    pub subservicios: Vec<Subservicio>,
}

/// Los precios y tiempos aún no los ha confirmado el salón (issue #25).
pub const CATALOGO_PROVISIONAL: bool = true;

const DATOS: &str = include_str!("../datos/catalogo.json");

/// El catálogo real. Si el JSON incrustado no se pudiera leer quedaría vacío, y el test que cuenta sus 54 opciones lo
/// delataría.
#[must_use]
pub fn catalogo() -> &'static [Categoria] {
    static CATALOGO: OnceLock<Vec<Categoria>> = OnceLock::new();
    CATALOGO.get_or_init(|| serde_json::from_str(DATOS).unwrap_or_default())
}

/// Una opción se reserva en línea solo si tiene una duración positiva.
#[must_use]
pub fn es_reservable(opcion: &Opcion) -> bool {
    opcion.minutos.unwrap_or(0) > 0
}

/// Subservicios con alguna opción reservable, cada uno solo con sus opciones reservables.
#[must_use]
pub fn subservicios_reservables(categoria: &Categoria) -> Vec<Subservicio> {
    categoria
        .subservicios
        .iter()
        .map(|s| Subservicio {
            opciones: s.opciones.iter().filter(|o| es_reservable(o)).cloned().collect(),
            ..s.clone()
        })
        .filter(|s| !s.opciones.is_empty())
        .collect()
}

/// Categorías con algún subservicio reservable, en el orden del catálogo.
#[must_use]
pub fn categorias_reservables(catalogo: &[Categoria]) -> Vec<Categoria> {
    catalogo
        .iter()
        .map(|c| Categoria {
            subservicios: subservicios_reservables(c),
            ..c.clone()
        })
        .filter(|c| !c.subservicios.is_empty())
        .collect()
}

/// Dónde está una opción del catálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpcionEncontrada<'a> {
    pub categoria: &'a Categoria,
    pub subservicio: &'a Subservicio,
    pub opcion: &'a Opcion,
}

/// Busca una opción por su id; también las NO reservables (quien reserve debe comprobar `es_reservable`).
#[must_use]
pub fn buscar_opcion<'a>(id: &str, catalogo: &'a [Categoria]) -> Option<OpcionEncontrada<'a>> {
    catalogo.iter().find_map(|categoria| {
        categoria.subservicios.iter().find_map(|subservicio| {
            subservicio
                .opciones
                .iter()
                .find(|o| o.id == id)
                .map(|opcion| OpcionEncontrada {
                    categoria,
                    subservicio,
                    opcion,
                })
        })
    })
}

/// 45 → «45 min», 60 → «1 h», 75 → «1 h 15 min».
#[must_use]
pub fn duracion_legible(minutos: u32) -> String {
    let horas = minutos / 60;
    let resto = minutos % 60;
    if horas == 0 {
        return format!("{resto} min");
    }
    if resto == 0 {
        format!("{horas} h")
    } else {
        format!("{horas} h {resto} min")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opcion(id: &str, clave: Option<&str>, etiqueta: &str, precio: Option<u32>, minutos: Option<u32>) -> Opcion {
        Opcion {
            id: id.to_owned(),
            clave: clave.map(str::to_owned),
            etiqueta: etiqueta.to_owned(),
            precio,
            minutos,
        }
    }

    /// Catálogo mínimo de test, escrito a mano (anti-tautología).
    fn mini() -> Vec<Categoria> {
        vec![
            Categoria {
                id: "a".into(),
                nombre: "Categoría A".into(),
                subservicios: vec![
                    Subservicio {
                        id: "a1".into(),
                        nombre: "Con opciones mixtas".into(),
                        pregunta: "¿Largo?".into(),
                        opciones: vec![
                            opcion("a1-s", Some("S"), "Corta", Some(20), Some(60)),
                            opcion("a1-xl", Some("XL"), "Extra", None, None),
                        ],
                    },
                    Subservicio {
                        id: "a2".into(),
                        nombre: "Solo consultar".into(),
                        pregunta: "Precio".into(),
                        opciones: vec![opcion("a2-1", None, "Consultar", None, None)],
                    },
                ],
            },
            Categoria {
                id: "b".into(),
                nombre: "Categoría B (nada reservable)".into(),
                subservicios: vec![Subservicio {
                    id: "b1".into(),
                    nombre: "Duración cero".into(),
                    pregunta: "Precio".into(),
                    opciones: vec![opcion("b1-1", None, "Cero", Some(0), Some(0))],
                }],
            },
        ]
    }

    fn ids_categorias(cs: &[Categoria]) -> Vec<&str> {
        cs.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn criterio_1_categorias_reservables_del_catalogo_real_en_orden() {
        let nombres: Vec<String> = categorias_reservables(catalogo())
            .into_iter()
            .map(|c| c.nombre)
            .collect();
        assert_eq!(nombres, ["Manicura", "Pedicura", "Depilación", "Retirada", "Manipedi"]);
    }

    #[test]
    fn criterio_1_una_categoria_sin_subservicio_reservable_no_aparece() {
        assert_eq!(ids_categorias(&categorias_reservables(&mini())), ["a"]);
    }

    #[test]
    fn criterio_2_una_opcion_sin_duracion_no_es_reservable() {
        let cat = catalogo();
        assert!(!es_reservable(
            buscar_opcion("manicura-rusa-xl-xxl", cat).unwrap().opcion
        ));
        assert!(es_reservable(buscar_opcion("manicura-rusa-m", cat).unwrap().opcion));
        assert!(!es_reservable(&opcion("x", None, "x", Some(10), None)));
        assert!(!es_reservable(&opcion("x", None, "x", Some(10), Some(0))));
        assert!(es_reservable(&opcion("x", None, "x", None, Some(1))));
    }

    #[test]
    fn criterio_3_subservicios_reservables_solo_con_sus_opciones_reservables() {
        let subs = subservicios_reservables(&mini()[0]);
        assert_eq!(subs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a1"]);
        assert_eq!(
            subs[0].opciones.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(),
            ["a1-s"]
        );
    }

    #[test]
    fn criterio_3_en_el_catalogo_real() {
        let reservables = categorias_reservables(catalogo());
        let manicura = reservables.iter().find(|c| c.id == "manicura").unwrap();
        let ids: Vec<&str> = manicura.subservicios.iter().map(|s| s.id.as_str()).collect();
        assert!(!ids.contains(&"manicura-reparacion"));
        assert!(ids.contains(&"manicura-rusa"));
        let pedicura = reservables.iter().find(|c| c.id == "pedicura").unwrap();
        let ids: Vec<&str> = pedicura.subservicios.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            ["pedicura-con-durezas", "pedicura-sin-durezas", "pedicura-limar-cortar"]
        );
    }

    #[test]
    fn criterio_4_buscar_devuelve_categoria_subservicio_y_opcion() {
        let r = buscar_opcion("manicura-rusa-m", catalogo()).unwrap();
        assert_eq!(r.categoria.nombre, "Manicura");
        assert_eq!(
            r.subservicio.nombre,
            "Manicura Completa con Base Proteínica (Técnica Rusa)"
        );
        assert_eq!(
            *r.opcion,
            opcion("manicura-rusa-m", Some("M"), "Uña Mediana", Some(29), Some(60))
        );
    }

    #[test]
    fn criterio_4_ultima_categoria_y_catalogo_inyectado() {
        assert_eq!(
            buscar_opcion("manipedi-1", catalogo()).unwrap().opcion.minutos,
            Some(45)
        );
        let mini = mini();
        assert_eq!(buscar_opcion("a1-s", &mini).unwrap().subservicio.id, "a1");
    }

    #[test]
    fn criterio_4_un_id_inexistente_no_se_encuentra() {
        assert!(buscar_opcion("no-existe", catalogo()).is_none());
        assert!(buscar_opcion("manicura-rusa-m", &mini()).is_none());
    }

    #[test]
    fn criterio_5_duracion_legible() {
        for (minutos, texto) in [
            (45, "45 min"),
            (60, "1 h"),
            (75, "1 h 15 min"),
            (120, "2 h"),
            (30, "30 min"),
        ] {
            assert_eq!(duracion_legible(minutos), texto);
        }
    }

    #[test]
    fn criterio_6_ids_unicos_54_opciones_y_provisional() {
        let ids: Vec<&str> = catalogo()
            .iter()
            .flat_map(|c| {
                c.subservicios
                    .iter()
                    .flat_map(|s| s.opciones.iter().map(|o| o.id.as_str()))
            })
            .collect();
        let unicos: std::collections::HashSet<&str> = ids.iter().copied().collect();
        assert_eq!(unicos.len(), ids.len());
        assert_eq!(ids.len(), 54);
        assert!(std::hint::black_box(CATALOGO_PROVISIONAL));
    }
}
