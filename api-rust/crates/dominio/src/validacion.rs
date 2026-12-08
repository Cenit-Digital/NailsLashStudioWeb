//! La validación de `POST /reservas` en el servidor (port de `api/src/validacion.ts`). Contrato:
//! `features/reserva_citas.feature` @s27 (opción inexistente o no reservable) y las reglas de @s18.
//!
//! Nada de lo que escribe la clienta llega a una cabecera de email ni al título del evento con saltos de línea: el
//! nombre rechaza los caracteres de control y el email, cualquier espacio. Las longitudes cuentan unidades UTF-16 y las
//! clases de caracteres son ASCII, como `.length`, `\d` y `\w` en JavaScript.

use serde_json::Value;

use crate::catalogo::{OpcionEncontrada, buscar_opcion, catalogo, es_reservable};
use crate::tiempo::{instante, iso_utc};

/// El cuerpo de la reserva, ya normalizado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeticionReserva {
    pub opcion: String,
    /// El `inicio` ISO UTC tal cual lo dio `horas_disponibles`.
    pub inicio: String,
    pub nombre: String,
    pub telefono: String,
    pub email: String,
    /// UUID que genera el modal para cada reserva: la clave de idempotencia (@s24).
    pub clave: String,
    pub turnstile: String,
}

/// Una petición válida, con su opción del catálogo y su duración.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Valida {
    pub peticion: PeticionReserva,
    pub encontrada: OpcionEncontrada<'static>,
    pub minutos: u32,
}

/// El primer campo inválido, con el nombre que devuelve la API (`{codigo:'peticion-invalida', campo}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("campo inválido: {0}")]
pub struct CampoInvalido(pub &'static str);

/// La opción del catálogo si existe y se reserva en línea (@s27).
#[must_use]
pub fn opcion_reservable(id: Option<&str>) -> Option<OpcionEncontrada<'static>> {
    buscar_opcion(id?, catalogo()).filter(|e| es_reservable(e.opcion))
}

/// Valida y normaliza el cuerpo.
///
/// # Errors
///
/// [`CampoInvalido`] con el primer campo que no pasa, en el orden del contrato.
pub fn validar_reserva(cuerpo: &Value) -> Result<Valida, CampoInvalido> {
    let Some(c) = cuerpo.as_object() else {
        return Err(CampoInvalido("cuerpo"));
    };
    let texto = |campo: &str| c.get(campo).and_then(Value::as_str);

    let opcion = texto("opcion");
    let encontrada = opcion_reservable(opcion).ok_or(CampoInvalido("opcion"))?;

    let inicio = texto("inicio")
        .filter(|i| inicio_canonico(i))
        .ok_or(CampoInvalido("inicio"))?;

    let nombre = texto("nombre")
        .map(str::trim)
        .filter(|n| nombre_valido(n))
        .ok_or(CampoInvalido("nombre"))?;

    let telefono = texto("telefono")
        .map(str::trim)
        .filter(|t| telefono_valido(t))
        .ok_or(CampoInvalido("telefono"))?;

    let email = texto("email")
        .map(str::trim)
        .filter(|e| email_valido(e))
        .ok_or(CampoInvalido("email"))?;

    let clave = texto("clave").filter(|k| es_uuid(k)).ok_or(CampoInvalido("clave"))?;

    let turnstile = texto("turnstile")
        .filter(|t| (1..=2048).contains(&utf16(t)))
        .ok_or(CampoInvalido("turnstile"))?;

    Ok(Valida {
        peticion: PeticionReserva {
            opcion: opcion.unwrap_or_default().to_owned(),
            inicio: inicio.to_owned(),
            nombre: nombre.to_owned(),
            telefono: telefono.to_owned(),
            email: email.to_owned(),
            clave: clave.to_owned(),
            turnstile: turnstile.to_owned(),
        },
        minutos: encontrada.opcion.minutos.unwrap_or(0),
        encontrada,
    })
}

/// La longitud en unidades UTF-16, como `.length` en JavaScript.
fn utf16(texto: &str) -> usize {
    texto.encode_utf16().count()
}

/// Solo el ISO UTC canónico de `toISOString` de una media hora: una fecha imposible no pasa.
fn inicio_canonico(inicio: &str) -> bool {
    inicio.ends_with(":00.000Z") && instante(inicio).is_some_and(|t| iso_utc(t) == inicio)
}

fn nombre_valido(nombre: &str) -> bool {
    (1..=80).contains(&utf16(nombre)) && nombre.chars().all(|c| u32::from(c) >= 32 && u32::from(c) != 127)
}

/// `^[\d +()-]+$`, como mucho 20 caracteres y al menos 9 dígitos.
fn telefono_valido(telefono: &str) -> bool {
    utf16(telefono) <= 20
        && !telefono.is_empty()
        && telefono
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '+' | '(' | ')' | '-'))
        && telefono.chars().filter(char::is_ascii_digit).count() >= 9
}

/// `\w` de JavaScript: `[A-Za-z0-9_]`.
fn palabra(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `^[\w.%+-]+@[\w.-]+\.[a-z]{2,}$` sin distinguir mayúsculas, y como mucho 254 caracteres.
fn email_valido(email: &str) -> bool {
    let Some((local, dominio)) = email.split_once('@') else {
        return false;
    };
    let Some((nombre, tld)) = dominio.rsplit_once('.') else {
        return false;
    };
    utf16(email) <= 254
        && !local.is_empty()
        && local.chars().all(|c| palabra(c) || matches!(c, '.' | '%' | '+' | '-'))
        && !nombre.is_empty()
        && dominio.chars().all(|c| palabra(c) || matches!(c, '.' | '-'))
        && tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic())
}

/// Un UUID en minúsculas: `^[\da-f]{8}-[\da-f]{4}-[\da-f]{4}-[\da-f]{4}-[\da-f]{12}$`.
fn es_uuid(clave: &str) -> bool {
    clave.split('-').map(str::len).eq([8, 4, 4, 4, 12])
        && clave
            .chars()
            .all(|c| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Una petición válida escrita a mano (anti-tautología).
    fn peticion(cambios: &Value) -> Value {
        let mut base = json!({
            "opcion": "manicura-rusa-m",
            "inicio": "2026-11-03T09:00:00.000Z",
            "nombre": "Ana",
            "telefono": "625 22 33 66",
            "email": "ana@mail.es",
            "clave": "0f8fad5b-d9cb-469f-a165-70867728950e",
            "turnstile": "token-de-turnstile",
        });
        for (k, v) in cambios.as_object().unwrap() {
            base[k] = v.clone();
        }
        base
    }

    fn rechazado(cuerpo: &Value) -> Option<&'static str> {
        validar_reserva(cuerpo).err().map(|CampoInvalido(c)| c)
    }

    fn con(campo: &str, valor: Value) -> Option<&'static str> {
        let mut cambios = serde_json::Map::new();
        cambios.insert(campo.to_owned(), valor);
        rechazado(&peticion(&Value::Object(cambios)))
    }

    #[test]
    fn acepta_una_peticion_valida_con_su_opcion_y_minutos() {
        let v = validar_reserva(&peticion(&json!({}))).unwrap();
        assert_eq!(
            v.peticion,
            PeticionReserva {
                opcion: "manicura-rusa-m".into(),
                inicio: "2026-11-03T09:00:00.000Z".into(),
                nombre: "Ana".into(),
                telefono: "625 22 33 66".into(),
                email: "ana@mail.es".into(),
                clave: "0f8fad5b-d9cb-469f-a165-70867728950e".into(),
                turnstile: "token-de-turnstile".into(),
            }
        );
        assert_eq!(v.minutos, 60);
        assert_eq!(v.encontrada.categoria.nombre, "Manicura");
        assert_eq!(
            v.encontrada.subservicio.nombre,
            "Manicura Completa con Base Proteínica (Técnica Rusa)"
        );
        assert_eq!(v.encontrada.opcion.etiqueta, "Uña Mediana");
        assert_eq!(v.encontrada.opcion.precio, Some(29));
    }

    #[test]
    fn recorta_los_espacios_del_nombre_el_telefono_y_el_email() {
        let v = validar_reserva(&peticion(&json!({
            "nombre": "  Ana  ", "telefono": " 625223366 ", "email": " ana@mail.es "
        })))
        .unwrap();
        assert_eq!(
            (
                v.peticion.nombre.as_str(),
                v.peticion.telefono.as_str(),
                v.peticion.email.as_str()
            ),
            ("Ana", "625223366", "ana@mail.es")
        );
    }

    #[test]
    fn s27_opcion_inexistente_no_reservable_o_no_texto() {
        assert_eq!(con("opcion", json!("manicura-rusa-xl-xxl")), Some("opcion"));
        assert_eq!(con("opcion", json!("no-existe")), Some("opcion"));
        assert_eq!(con("opcion", json!(7)), Some("opcion"));
    }

    #[test]
    fn un_cuerpo_que_no_es_un_objeto() {
        for c in [json!(null), json!("texto"), json!(3), json!(["a"])] {
            assert_eq!(rechazado(&c), Some("cuerpo"), "{c}");
        }
    }

    #[test]
    fn s18_nombre() {
        for n in [json!(""), json!("   "), json!(7)] {
            assert_eq!(con("nombre", n.clone()), Some("nombre"), "{n}");
        }
        assert_eq!(con("nombre", json!("a".repeat(80))), None);
        assert_eq!(con("nombre", json!("a".repeat(81))), Some("nombre"));
        for n in [
            "Ana\r\nBcc: x@y.es",
            "Ana\nB",
            "Ana\u{0000}",
            "Ana\u{007f}",
            "Ana\u{001f}",
        ] {
            assert_eq!(con("nombre", json!(n)), Some("nombre"), "{n:?}");
        }
        assert_eq!(con("nombre", json!("María Íñiguez")), None);
    }

    #[test]
    fn s18_telefono() {
        for t in [
            json!("12"),
            json!("12345678"),
            json!("1234 5678"),
            json!("abcdefghij"),
            json!("625223366x"),
            json!("x625223366"),
            json!(7),
            json!("+34 (625) 22-33-66 0000000"),
        ] {
            assert_eq!(con("telefono", t.clone()), Some("telefono"), "{t}");
        }
        for t in ["123456789", "+34 625 22 33 66", "(625) 22-33-66"] {
            assert_eq!(con("telefono", json!(t)), None, "{t}");
        }
        assert_eq!(con("telefono", json!("1".repeat(20))), None);
        assert_eq!(con("telefono", json!("1".repeat(21))), Some("telefono"));
    }

    #[test]
    fn s18_email() {
        for e in [
            json!("ana@"),
            json!("ana"),
            json!("@mail.es"),
            json!("ana@mail"),
            json!("ana @mail.es"),
            json!("ana@mail.es\r\nBcc: x@y.es"),
            json!("a@b@c.es"),
            json!("x@a.com,b.es"),
            json!("a<b@mail.es"),
            json!("\"a\"@mail.es"),
            json!("ana@mail.e"),
            json!("ana@mail.e5"),
            json!("ana@ma il.es"),
            json!("ñ@mail.es"),
            json!(7),
        ] {
            assert_eq!(con("email", e.clone()), Some("email"), "{e}");
        }
        for e in ["ana.maria+citas@mail-x.es", "A_B%1@Mail.ES", "ana@sub.mail.com"] {
            assert_eq!(con("email", json!(e)), None, "{e}");
        }
        let largo = |n: usize| format!("{}@mail.es", "a".repeat(n - 8));
        assert_eq!(con("email", json!(largo(254))), None);
        assert_eq!(con("email", json!(largo(255))), Some("email"));
    }

    #[test]
    fn inicio_solo_el_iso_utc_exacto() {
        for i in [
            json!("2026-11-03T10:00:00+01:00"),
            json!("2026-11-03T09:00:00Z"),
            json!("2026-11-03T09:00"),
            json!("x2026-11-03T09:00:00.000Z"),
            json!("2026-11-03T09:00:00.000Zx"),
            json!("2026-11-03T09:00:01.000Z"),
            json!("2026-13-45T25:00:00.000Z"),
            json!("2026-02-30T09:00:00.000Z"),
            json!("+002026-11-03T09:00:00.000Z"),
            json!(7),
        ] {
            assert_eq!(con("inicio", i.clone()), Some("inicio"), "{i}");
        }
    }

    #[test]
    fn s24_clave_un_uuid_en_minusculas() {
        for k in [
            json!(""),
            json!("0F8FAD5B-D9CB-469F-A165-70867728950E"),
            json!("0f8fad5bd9cb469fa16570867728950e"),
            json!("x0f8fad5b-d9cb-469f-a165-70867728950e"),
            json!("0f8fad5b-d9cb-469f-a165-70867728950ex"),
            json!("0f8fad5b-d9cb-469f-a165-70867728950g"),
            json!(7),
        ] {
            assert_eq!(con("clave", k.clone()), Some("clave"), "{k}");
        }
    }

    #[test]
    fn token_de_turnstile() {
        assert_eq!(con("turnstile", json!("")), Some("turnstile"));
        assert_eq!(con("turnstile", json!(7)), Some("turnstile"));
        assert_eq!(con("turnstile", json!("t".repeat(2048))), None);
        assert_eq!(con("turnstile", json!("t".repeat(2049))), Some("turnstile"));
    }
}
