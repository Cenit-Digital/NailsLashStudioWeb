//! La aplicación de Laravel: rutas, middleware, errores y servicios (el `src/app.rs` del esqueleto `laravel/rust`).

use std::sync::Arc;

use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use laravel::http::middleware::{
    ConvertEmptyStringsToNull, HandleCors, LimitBody, SpoofMethods, Timeout, TrimStrings, TrustHosts,
};
use laravel::routing::Router;

use crate::cache::CacheOcupacion;
use crate::config::Config;
use crate::http::{self, origen_y_cors};
use crate::metricas::{self, Metricas, medir};
use crate::servicios::avisos::AvisosLog;
use crate::servicios::candado_pg::CandadoPg;
use crate::servicios::google::GoogleApi;
use crate::servicios::turnstile::TurnstileCloudflare;
use crate::servicios::{Ajustes, Avisos, Candado, Google, Turnstile};

/// El cuerpo de una reserva cabe de sobra en 16 KiB (`bodyLimit` de `app.ts`).
const LIMITE_RESERVA: usize = 16 * 1024;

/// Lo que dura la caché de la ocupación.
const CACHE_MS: i64 = 60_000;

fn rutas(route: &mut Router) {
    route.get("/salud", http::salud);
    route.get("/dias", http::dias);
    route.get("/horas", http::horas);
    // Sin el plazo de 30 s del framework: con el candado (30 s de espera) y Google (10 s por llamada) una reserva
    // legítima puede pasar de 30 s, y `app.ts` no la cortaba.
    route
        .post("/reservas", http::reservas)
        .middleware((LimitBody::bytes(LIMITE_RESERVA), Timeout::none()));
    route.get("/metrics", metricas::exponer);
}

/// La aplicación sin los servicios externos (`produccion` añade los reales; `testing`, los dobles).
pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_routing(|routing, _| {
            routing.routes(rutas);
        })
        .with_middleware(|middleware, _| {
            // Detrás del ingress del clúster: `X-Forwarded-For` llega tal cual y `reservas` lee su primer valor, como
            // `app.ts`. Fuera los middleware que cambian la entrada o el CORS: la API responde como la de Hono.
            middleware
                .trust_proxies(["*"])
                .remove::<HandleCors>()
                .remove::<TrustHosts>()
                .remove::<SpoofMethods>()
                .remove::<TrimStrings>()
                .remove::<ConvertEmptyStringsToNull>()
                .append(medir)
                .append(origen_y_cors);
        })
        .with_errors(|errors, _| {
            errors.respond(http::cuerpo_rechazado);
        })
        .with_services(|app| {
            app.instance(CacheOcupacion::new(CACHE_MS));
            app.instance(Metricas::default());
        })
}

/// La aplicación con los servicios reales de la configuración.
pub fn produccion(config: Config) -> ApplicationBuilder {
    configure()
        .with_env("SERVER_PORT", config.puerto.to_string())
        .with_services(move |app| {
            app.instance_as(Arc::new(GoogleApi::new(config.google)) as Arc<dyn Google>);
            app.instance_as(Arc::new(TurnstileCloudflare::new(config.turnstile_secreto)) as Arc<dyn Turnstile>);
            // Una conexión: `citas_app` tiene CONNECTION LIMIT 2 y la API de TS usa la otra durante el canario.
            let candado = CandadoPg::new(config.database_url, 1).con_password(config.database_password);
            app.instance_as(Arc::new(candado) as Arc<dyn Candado>);
            app.instance_as(Arc::new(AvisosLog) as Arc<dyn Avisos>);
            app.instance(Ajustes {
                calendarios: config.calendarios,
                email_salon: config.email_salon,
            });
        })
}
