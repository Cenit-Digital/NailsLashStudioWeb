//! La configuración del servidor, leída SOLO del entorno (@s28: ningún secreto en el código, que es público; port de
//! `api/src/config.ts`). Si falta algo, el arranque falla nombrando las variables, nunca mostrando sus valores.
//!
//! No usa `#[derive(Section)]` del framework: su error de variable obligatoria nombra una sola variable y en otro idioma,
//! y el contrato de arranque pide la lista completa en el orden de `config.ts`.

use crate::servicios::google::ConfigGoogle;

/// Todo lo que el backend lee del entorno.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub puerto: u16,
    /// Ids de los calendarios de las trabajadoras, en orden: «la primera libre» es la primera.
    pub calendarios: Vec<String>,
    pub google: ConfigGoogle,
    pub email_salon: String,
    pub turnstile_secreto: String,
    pub database_url: String,
    /// `PGPASSWORD`, opcional: la contraseña si `DATABASE_URL` no la lleva (como node-postgres).
    pub database_password: Option<String>,
}

/// Por qué no arranca.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorConfig {
    #[error("Faltan variables de entorno: {}", .0.join(", "))]
    Faltan(Vec<&'static str>),
    #[error("PORT inválido")]
    PuertoInvalido,
}

const OBLIGATORIAS: [&str; 7] = [
    "GOOGLE_CLIENT_ID",
    "GOOGLE_CLIENT_SECRET",
    "GOOGLE_REFRESH_TOKEN",
    "CITAS_REMITENTE",
    "CITAS_EMAIL_SALON",
    "TURNSTILE_SECRETO",
    "DATABASE_URL",
];

/// Lee la configuración de un entorno (`std::env::var` en `main`, un mapa en los tests).
///
/// # Errors
///
/// [`ErrorConfig::Faltan`] con todas las variables vacías o ausentes, o [`ErrorConfig::PuertoInvalido`] si `PORT` no es
/// un entero de 1 a 65535.
pub fn leer_config(entorno: impl Fn(&str) -> Option<String>) -> Result<Config, ErrorConfig> {
    let valor = |nombre: &str| entorno(nombre).unwrap_or_default();
    let calendarios: Vec<String> = valor("CITAS_CALENDARIOS")
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    let faltan: Vec<&'static str> = calendarios
        .is_empty()
        .then_some("CITAS_CALENDARIOS")
        .into_iter()
        .chain(OBLIGATORIAS.into_iter().filter(|nombre| valor(nombre).is_empty()))
        .collect();
    if !faltan.is_empty() {
        return Err(ErrorConfig::Faltan(faltan));
    }

    let puerto = entorno("PORT")
        .map_or(Ok(8080), |texto| texto.trim().parse::<u16>())
        .ok()
        .filter(|p| *p >= 1)
        .ok_or(ErrorConfig::PuertoInvalido)?;

    Ok(Config {
        puerto,
        calendarios,
        google: ConfigGoogle {
            client_id: valor("GOOGLE_CLIENT_ID"),
            client_secret: valor("GOOGLE_CLIENT_SECRET"),
            refresh_token: valor("GOOGLE_REFRESH_TOKEN"),
            remitente: valor("CITAS_REMITENTE"),
        },
        email_salon: valor("CITAS_EMAIL_SALON"),
        turnstile_secreto: valor("TURNSTILE_SECRETO"),
        database_url: valor("DATABASE_URL"),
        database_password: entorno("PGPASSWORD").filter(|p| !p.is_empty()),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn entorno(cambios: &[(&str, Option<&str>)]) -> impl Fn(&str) -> Option<String> {
        let mut mapa: HashMap<String, String> = [
            (
                "CITAS_CALENDARIOS",
                " cal-1@group.calendar.google.com , cal-2@group.calendar.google.com ",
            ),
            ("GOOGLE_CLIENT_ID", "id"),
            ("GOOGLE_CLIENT_SECRET", "secreto"),
            ("GOOGLE_REFRESH_TOKEN", "refresco"),
            ("CITAS_REMITENTE", "citas@cenit.es"),
            ("CITAS_EMAIL_SALON", "salon@nails.es"),
            ("TURNSTILE_SECRETO", "turnstile"),
            ("DATABASE_URL", "postgres://u:p@pg:5432/citas"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        for (clave, valor) in cambios {
            match valor {
                Some(v) => mapa.insert((*clave).to_owned(), (*v).to_owned()),
                None => mapa.remove(*clave),
            };
        }
        move |nombre| mapa.get(nombre).cloned()
    }

    #[test]
    fn lee_la_configuracion_completa_y_el_puerto_por_defecto_es_8080() {
        assert_eq!(
            leer_config(entorno(&[])).unwrap(),
            Config {
                puerto: 8080,
                calendarios: vec![
                    "cal-1@group.calendar.google.com".into(),
                    "cal-2@group.calendar.google.com".into()
                ],
                google: ConfigGoogle {
                    client_id: "id".into(),
                    client_secret: "secreto".into(),
                    refresh_token: "refresco".into(),
                    remitente: "citas@cenit.es".into(),
                },
                email_salon: "salon@nails.es".into(),
                turnstile_secreto: "turnstile".into(),
                database_url: "postgres://u:p@pg:5432/citas".into(),
                database_password: None,
            }
        );
    }

    #[test]
    fn pgpassword_es_opcional_y_una_vacia_no_cuenta() {
        let con = leer_config(entorno(&[("PGPASSWORD", Some("clave"))])).unwrap();
        assert_eq!(con.database_password.as_deref(), Some("clave"));
        let vacia = leer_config(entorno(&[("PGPASSWORD", Some(""))])).unwrap();
        assert_eq!(vacia.database_password, None);
    }

    #[test]
    fn respeta_port() {
        assert_eq!(leer_config(entorno(&[("PORT", Some("3000"))])).unwrap().puerto, 3000);
    }

    #[test]
    fn rechaza_un_port_invalido() {
        for port in ["0", "-1", "70000", "abc", "80.5"] {
            let error = leer_config(entorno(&[("PORT", Some(port))])).unwrap_err();
            assert_eq!(error.to_string(), "PORT inválido", "{port}");
        }
    }

    #[test]
    fn acepta_los_extremos_1_y_65535() {
        assert_eq!(leer_config(entorno(&[("PORT", Some("1"))])).unwrap().puerto, 1);
        assert_eq!(leer_config(entorno(&[("PORT", Some("65535"))])).unwrap().puerto, 65535);
    }

    #[test]
    fn si_falta_algo_lo_dice_por_su_nombre_y_sin_mostrar_ningun_valor() {
        let error = leer_config(entorno(&[
            ("GOOGLE_CLIENT_SECRET", None),
            ("DATABASE_URL", Some("")),
            ("TURNSTILE_SECRETO", None),
        ]))
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Faltan variables de entorno: GOOGLE_CLIENT_SECRET, TURNSTILE_SECRETO, DATABASE_URL"
        );
    }

    #[test]
    fn sin_citas_calendarios_falta() {
        let error = leer_config(entorno(&[("CITAS_CALENDARIOS", None)])).unwrap_err();
        assert_eq!(error.to_string(), "Faltan variables de entorno: CITAS_CALENDARIOS");
    }

    #[test]
    fn una_lista_de_calendarios_vacia_cuenta_como_falta() {
        let error = leer_config(entorno(&[("CITAS_CALENDARIOS", Some(" , "))])).unwrap_err();
        assert_eq!(error.to_string(), "Faltan variables de entorno: CITAS_CALENDARIOS");
    }
}
