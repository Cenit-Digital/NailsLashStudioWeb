# api-rust: el backend de citas en Laravel for Rust

Port de `api/` (Hono + `pg`) a [Laravel for Rust](https://github.com/laravel/rust-framework) `=0.2.0`. Nació del spike
#62 y es la Ola 1 de la adopción de Laravel Rust en Cenit Digital. Mismo contrato HTTP que la de TS: `GET /dias`,
`GET /horas`, `POST /reservas` y `GET /salud`. Añade `GET /metrics` (Prometheus). La ruta `/up` del framework no se usa: el middleware de origen la rechaza (403) como
cualquier ruta que no sea `/salud` ni `/metrics`, y las sondas usan `/salud`.

## Qué es canónico durante la transición

| Pieza                      | Canónico hoy                                          | Notas                                                                                                                                                                                                                                                                                                  |
| -------------------------- | ----------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Contrato HTTP              | `api/` (TS)                                           | `api-rust/` lo copia. Un cambio de contrato va primero a `api/src/app.test.ts` y se porta aquí, con su test en `crates/app/tests/http.rs`.                                                                                                                                                             |
| Catálogo y datos del salón | `src/lib/citas/catalogo-datos.ts` y `src/lib/site.ts` | `crates/dominio/datos/*.json` se generan con `tools/exportar-datos.ts`. La CI falla si se quedan atrás (job «Deriva»).                                                                                                                                                                                 |
| Escenarios                 | `features/reserva_citas.feature`                      | Los tests de los dos backends citan los mismos `@sN`.                                                                                                                                                                                                                                                  |
| Imagen                     | las dos                                               | `nailslashstudioweb-citas-api` (TS, `api-image.yml`) y `nailslashstudioweb-citas-api-rust` (Rust, `api-rust-imagen.yml`).                                                                                                                                                                              |
| Despliegue                 | ninguno de los dos todavía                            | `nails-citas` está suspendido en KubernetesInfrastructure: el salón real reserva por el Portal de Citas (decisión de Pablo del 18-11-2026). Es la referencia verificada de la Ola 1: Pablo eligió la Academia como primera migración real (8-12-2026), así que este backend no se despliega por ahora. |

**Cuándo deja de ser canónico `api/`:** cuando el backend de Rust lleve 7 días con el 100 % del tráfico en producción y sin
alertas. Entonces otra PR borra `api/` y `api-image.yml`, y este README pasa a decir que `api-rust/` es el único backend.
Hasta ese día, cualquier cambio de comportamiento se hace en los dos.

## Estructura

- `crates/dominio`: la lógica pura (catálogo, horario, disponibilidad, validación, mensajes y reserva). No depende de
  Laravel ni de tokio; lo comprueba la CI con `cargo tree -p dominio -e normal`.
- `crates/app`: la aplicación HTTP sobre el esqueleto `laravel/rust`, con el contenedor de servicios (Google, Turnstile,
  candado de PostgreSQL y avisos) y los dobles de los tests (`src/testing.rs`).
- `tools/exportar-datos.ts`: exporta el catálogo y el NAP de la web al JSON del dominio.
- `tools/comparar-ts-rust.py`: compara las dos API petición a petición (estado, cuerpo y CORS). La usa la CI de la
  imagen y sirve para las pruebas de humo de un canario futuro (con `--con-google` contra dos despliegues reales).
- `Dockerfile`: dos etapas fijadas por digest, binario release y distroless `nonroot` (65532). Escucha en `0.0.0.0:8080`.

## Configuración (solo por el entorno)

Las mismas variables que `api/src/config.ts`: `CITAS_CALENDARIOS`, `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`,
`GOOGLE_REFRESH_TOKEN`, `CITAS_REMITENTE`, `CITAS_EMAIL_SALON`, `TURNSTILE_SECRETO`, `DATABASE_URL` y `PORT` (8080 por
defecto). Como node-postgres, si `DATABASE_URL` no lleva contraseña se usa `PGPASSWORD`. Abre **una** conexión a
PostgreSQL: el rol `citas_app` tiene `CONNECTION LIMIT 2` y en un canario junto a la de TS, la otra sería suya.

Las del framework las fija la imagen: `SERVER_HOST=0.0.0.0`, `APP_ENV=production`, `APP_DEBUG=false` y
`APP_BASE_PATH=/app`. Los registros van a stderr. `SERVER_SHUTDOWN_TIMEOUT` (20 s por defecto) es menor que los 30 s de
gracia del pod.

## CI

- `api-rust.yml`: fmt, clippy pedantic con `-D warnings`, tests (con el candado contra un PostgreSQL 17 real), dominio
  puro, deriva del catálogo, `cargo audit` y `cargo deny`, contrato de Turnstile contra Cloudflare real (tolera la caída
  de la red) y mutación del dominio (a mano y cada lunes).
- `api-rust-imagen.yml`: construye la imagen, la escanea con trivy, la arranca y la compara con la de TS. En `main`
  publica `:sha-<commit>` y deja su digest en el resumen.
- Renovate (`renovate.json`, solo `api-rust/` y sus dos workflows): `laravel-rust` y `laravel-rust-*` van en el grupo
  `laravel-rust`, con su etiqueta y 2 días de antigüedad mínima, y la imagen de Rust sube a la vez en el Dockerfile y en la
  CI. Las crates `laravel-rust-*` solo están en `Cargo.lock`: suben con `laravel-rust` (o con el mantenimiento del lockfile).

Nada de compilar en el servidor: la verificación es la CI (regla del host).
