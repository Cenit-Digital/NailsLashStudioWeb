//! La API HTTP (port de `api/src/app.ts`).
//!
//! Rutas:
//! - `GET /dias` y `GET /horas`: la disponibilidad para el modal, con la ocupación de Google guardada 60 s. Al crear
//!   una cita se vacía; la reserva nunca la usa.
//! - `POST /reservas`: confirma una cita (@s20-@s27).
//! - `GET /salud`: para las sondas del clúster. `GET /metrics`: Prometheus (H7).
//!
//! Solo atiende al origen de la web publicada (@s28). Cualquier otro origen, o ninguno, recibe 403 y ninguna cabecera
//! CORS. Un fallo de Google, Turnstile o PostgreSQL responde 503 con la salida para la clienta (@s25).
//!
//! El CORS es un middleware global propio y no el `HandleCors` del framework: el de Laravel responde el preflight con
//! 200 (no 204) y no deja pedir el 403 sin cabeceras para otro origen.

use dominio::catalogo::OpcionEncontrada;
use dominio::disponibilidad::{CalendarioOcupado, Consulta, dias_reservables, horas_disponibles};
use dominio::reserva::{Preparada, Resultado, cuerpo_servicio_no_disponible, respuesta};
use dominio::tiempo::{MS_POR_MINUTO, desde_ms, fecha, iso_utc};
use dominio::validacion::{opcion_reservable, validar_reserva};
use jiff::Timestamp;
use laravel::http::{HeaderValue, IntoResponse, Json, Method, Next, Request, Response, StatusCode, header, middleware};
use laravel::prelude::Inject;
use serde_json::{Value, json};

use crate::cache::CacheOcupacion;
use crate::metricas::Metricas;
use crate::reservar::{Dependencias, reservar};
use crate::servicios::{Ajustes, Avisos, Candado, ErrorServicio, Google, Turnstile};

/// El único origen al que se atiende.
pub const ORIGEN: &str = "https://cenit-digital.github.io";

/// Rutas que no pasan por la comprobación de origen (sondas y Prometheus).
const SIN_ORIGEN: [&str; 2] = ["/salud", "/metrics"];

/// 31 días cubren entera la ventana de 30 días de Madrid, empiece a la hora que empiece, y también si lo guardado tiene
/// hasta 60 s.
const DIAS_DE_OCUPACION: i64 = 31;

fn json_con(estado: StatusCode, cuerpo: Value) -> Response {
    (estado, Json(cuerpo)).into_response()
}

fn invalida(campo: &str) -> Response {
    json_con(
        StatusCode::BAD_REQUEST,
        json!({"codigo": "peticion-invalida", "campo": campo}),
    )
}

/// El 503 de @s25, con su línea en el log (sin datos personales).
fn no_disponible(avisos: &dyn Avisos, request: &Request, error: &ErrorServicio) -> Response {
    avisos.avisar(&format!("{} {}: {error}", request.method(), request.path()));
    json_con(StatusCode::SERVICE_UNAVAILABLE, cuerpo_servicio_no_disponible())
}

fn poner(respuesta: &mut Response, nombre: header::HeaderName, valor: &'static str) {
    respuesta.headers_mut().insert(nombre, HeaderValue::from_static(valor));
}

/// Middleware global: el origen (@s28) y el CORS exacto a ese origen, también en los errores.
#[middleware]
pub async fn origen_y_cors(request: Request, next: Next) -> Response {
    if SIN_ORIGEN.contains(&request.path()) {
        return next.run(request).await;
    }
    if request.header(header::ORIGIN) != Some(ORIGEN) {
        return json_con(StatusCode::FORBIDDEN, json!({"codigo": "origen"}));
    }
    let preflight = request.method() == Method::OPTIONS;
    let mut respuesta = if preflight {
        let mut vacia = Response::default().with_status(StatusCode::NO_CONTENT);
        poner(&mut vacia, header::ACCESS_CONTROL_MAX_AGE, "600");
        poner(&mut vacia, header::ACCESS_CONTROL_ALLOW_METHODS, "GET,POST");
        poner(&mut vacia, header::ACCESS_CONTROL_ALLOW_HEADERS, "Content-Type");
        vacia
    } else {
        next.run(request).await
    };
    poner(&mut respuesta, header::ACCESS_CONTROL_ALLOW_ORIGIN, ORIGEN);
    // Como `cors()` de Hono: `Vary: Origin` siempre y, en el preflight (que fija Allow-Headers), también
    // `Access-Control-Request-Headers`.
    let vary = if preflight {
        "Origin, Access-Control-Request-Headers"
    } else {
        "Origin"
    };
    poner(&mut respuesta, header::VARY, vary);
    respuesta
}

/// El primer valor de un parámetro de la query, decodificado como `URLSearchParams`.
fn parametro(request: &Request, nombre: &str) -> Option<String> {
    let query = request.uri().query()?;
    form_urlencoded::parse(query.as_bytes())
        .find(|(clave, _)| clave == nombre)
        .map(|(_, valor)| valor.into_owned())
}

fn minutos(encontrada: &OpcionEncontrada<'_>) -> u32 {
    encontrada.opcion.minutos.unwrap_or(0)
}

/// La ocupación de los próximos 31 días, de la caché corta.
async fn ocupacion(
    cache: &CacheOcupacion,
    google: Inject<dyn Google>,
    ajustes: &Ajustes,
    ahora: Timestamp,
) -> Result<Vec<CalendarioOcupado>, ErrorServicio> {
    let calendarios = ajustes.calendarios.clone();
    cache
        .obtener(ahora, move |ahora| async move {
            let hasta = desde_ms(ahora.as_millisecond() + DIAS_DE_OCUPACION * 24 * 60 * MS_POR_MINUTO)
                .ok_or_else(|| ErrorServicio("fecha fuera de rango".to_owned()))?;
            google.ocupacion(&calendarios, &iso_utc(ahora), &iso_utc(hasta)).await
        })
        .await
}

/// `GET /salud`.
pub async fn salud() -> Json<Value> {
    Json(json!({"ok": true}))
}

/// `GET /dias?opcion=…`.
pub async fn dias(
    google: Inject<dyn Google>,
    avisos: Inject<dyn Avisos>,
    ajustes: Inject<Ajustes>,
    cache: Inject<CacheOcupacion>,
    request: Request,
) -> Response {
    let Some(encontrada) = opcion_reservable(parametro(&request, "opcion").as_deref()) else {
        return invalida("opcion");
    };
    let ahora = laravel::now().timestamp();
    match ocupacion(&cache, google, &ajustes, ahora).await {
        Ok(calendarios) => {
            let consulta = Consulta::new(ahora, minutos(&encontrada), &calendarios);
            json_con(StatusCode::OK, json!({"dias": dias_reservables(&consulta)}))
        }
        Err(error) => no_disponible(&*avisos, &request, &error),
    }
}

/// `GET /horas?opcion=…&fecha=YYYY-MM-DD`.
pub async fn horas(
    google: Inject<dyn Google>,
    avisos: Inject<dyn Avisos>,
    ajustes: Inject<Ajustes>,
    cache: Inject<CacheOcupacion>,
    request: Request,
) -> Response {
    let Some(encontrada) = opcion_reservable(parametro(&request, "opcion").as_deref()) else {
        return invalida("opcion");
    };
    let Some(dia) = parametro(&request, "fecha").filter(|f| fecha(f).is_some()) else {
        return invalida("fecha");
    };
    let ahora = laravel::now().timestamp();
    match ocupacion(&cache, google, &ajustes, ahora).await {
        Ok(calendarios) => {
            let consulta = Consulta::new(ahora, minutos(&encontrada), &calendarios);
            json_con(StatusCode::OK, json!({"horas": horas_disponibles(&dia, &consulta)}))
        }
        Err(error) => no_disponible(&*avisos, &request, &error),
    }
}

fn nombre_resultado(resultado: &Resultado) -> &'static str {
    match resultado {
        Resultado::Creada(_) => "creada",
        Resultado::Repetida(_) => "repetida",
        Resultado::HoraOcupada => "hora-ocupada",
        Resultado::Verificacion => "verificacion",
        Resultado::ClaveReutilizada => "clave-reutilizada",
    }
}

/// `POST /reservas`.
#[expect(
    clippy::too_many_arguments,
    reason = "cada servicio llega por su propio `Inject` del contenedor, que es lo que los tests cambian por dobles"
)]
pub async fn reservas(
    google: Inject<dyn Google>,
    candado: Inject<dyn Candado>,
    turnstile: Inject<dyn Turnstile>,
    avisos: Inject<dyn Avisos>,
    ajustes: Inject<Ajustes>,
    cache: Inject<CacheOcupacion>,
    metricas: Inject<Metricas>,
    request: Request,
) -> Response {
    // Como `c.req.json()` de Hono: se lee el cuerpo sea cual sea su Content-Type.
    let cuerpo = request
        .content()
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
        .unwrap_or(Value::Null);
    let valida = match validar_reserva(&cuerpo) {
        Ok(valida) => valida,
        Err(error) => return invalida(error.0),
    };
    let Some(reserva) = Preparada::new(valida) else {
        return invalida("inicio");
    };
    let ip = request
        .header("x-forwarded-for")
        .map(|cabecera| cabecera.split(',').next().unwrap_or_default().trim().to_owned());
    let deps = Dependencias {
        google: google.into(),
        candado: candado.into(),
        turnstile: turnstile.into(),
        avisos: avisos.clone().into(),
        ajustes: ajustes.into(),
    };

    match reservar(&reserva, ip.as_deref(), laravel::now().timestamp(), &deps).await {
        Ok(resultado) => {
            metricas.reserva(nombre_resultado(&resultado));
            if matches!(resultado, Resultado::Creada(_)) {
                cache.invalidar();
            }
            let (estado, cuerpo) = respuesta(&resultado);
            json_con(
                StatusCode::from_u16(estado).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                cuerpo,
            )
        }
        Err(error) => {
            metricas.reserva("error");
            no_disponible(&*avisos, &request, &error)
        }
    }
}

/// Responder de errores: un cuerpo de `POST /reservas` que el framework rechaza al leerlo (JSON roto: 400; más de
/// 16 KiB: 413) responde como `app.ts`, `{codigo: 'peticion-invalida', campo: 'cuerpo'}`.
pub fn cuerpo_rechazado(respuesta: Response, _error: &laravel::Error, request: &Request) -> Response {
    let estado = respuesta.status();
    let de_reservas = request.path() == "/reservas" && request.method() == Method::POST;
    if de_reservas && (estado == StatusCode::BAD_REQUEST || estado == StatusCode::PAYLOAD_TOO_LARGE) {
        return json_con(estado, json!({"codigo": "peticion-invalida", "campo": "cuerpo"}));
    }
    respuesta
}
