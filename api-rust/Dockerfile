# Imagen del backend de citas en Laravel for Rust (`api-rust/`). La construye y publica `.github/workflows/api-rust-imagen.yml`
# (contexto: esta carpeta). Dos etapas, las dos fijadas por digest (Renovate las sube con su PR):
# - compilar: la misma imagen de Rust que la CI (rust-toolchain.toml pide 1.100.0, la que trae) y binario release.
# - final: distroless cc de Debian 13 (glibc, certificados de CA para Google y Turnstile; sin shell ni gestor de paquetes),
#   con su usuario nonroot (65532).
# Lo que el framework lee junto al binario (docs/deployment.md de laravel/rust-framework v0.2.0, «What goes on the server»):
# `public/`, `resources/` y `storage/`, todos en /app (APP_BASE_PATH). Esta API JSON no tiene vistas ni recursos: van
# vacíos. Los registros salen por stderr (LOG_CHANNEL por defecto), así que `storage/` no se escribe; en el clúster la raíz
# es de solo lectura y `storage/` lleva un emptyDir por si el framework lo necesitara.

FROM docker.io/library/rust:1.100.0-trixie@sha256:223cc32ddca8f3ee90c436dbc94b6b5f052ea7f9653c5201e9612f08ad7d21b8 AS compilar
WORKDIR /src
ENV CARGO_TERM_COLOR=never CARGO_INCREMENTAL=0
COPY . .
RUN cargo build --release --locked --bin citas-api \
    && install -D -m 0755 target/release/citas-api /salida/app/citas-api \
    && mkdir -p /salida/app/public /salida/app/resources/views /salida/app/storage/logs

FROM gcr.io/distroless/cc-debian13:nonroot@sha256:46bae1955087b0be4992274c775bbc94896c664fad4a45c0ab0cbbb6d4cf47ea
# El binario y las carpetas, de root y solo de lectura para el usuario que ejecuta; solo storage/ es suyo.
COPY --from=compilar /salida/app /app
COPY --from=compilar --chown=65532:65532 /salida/app/storage /app/storage
WORKDIR /app
# El servidor escucha por defecto en 127.0.0.1:8000: en un contenedor tiene que ser 0.0.0.0 (deployment.md, «Running the
# server»). `PORT` (8080 por defecto, como la API de TS) lo traduce `aplicacion.rs` a SERVER_PORT.
ENV APP_ENV=production \
    APP_DEBUG=false \
    APP_BASE_PATH=/app \
    SERVER_HOST=0.0.0.0 \
    PORT=8080
USER 65532:65532
EXPOSE 8080
ENTRYPOINT ["/app/citas-api"]
