#!/usr/bin/env python3
"""Compara la API de citas de TS (`api/`) con la de Rust (`api-rust/`) petición a petición.

Para cada caso manda la MISMA petición a las dos bases y exige el mismo estado, el mismo cuerpo JSON y las mismas
cabeceras CORS (y `Vary`). Sale con 1 si hay alguna diferencia y las imprime todas.

Casos:
- Siempre: los que se resuelven ANTES de Google y de PostgreSQL. /salud, el 403 de origen (sin Origin, con otro y con
  barra final), el preflight bueno y el malo, los 400 de validación de /dias, /horas y /reservas, el JSON roto, el 413
  de más de 16 KiB y el 403 de Turnstile. Este último pasa por Cloudflare de verdad si las dos API llevan la clave secreta
  de prueba que siempre falla (2x0000000000000000000000000000000AA).
- Con `--con-google`: además `GET /dias` y `GET /horas` válidos, que leen la ocupación de Google. Solo tienen sentido
  contra dos despliegues que leen los mismos calendarios. La caché de cada API dura 60 s: si una petición cae justo en
  un cambio de minuto o alguien reserva entre medias, se repite una vez.

Nunca crea una reserva: todos los POST fallan antes de Google.

Uso (sin dependencias, Python 3.10+):
    python3 -I comparar-ts-rust.py --ts http://127.0.0.1:8081 --rust http://127.0.0.1:8080 [--con-google]
"""

from __future__ import annotations

import argparse
import datetime as dt
import http.client
import json
import sys
import time
import urllib.parse
from dataclasses import dataclass, field

ORIGEN = "https://cenit-digital.github.io"
CABECERAS = (
    "access-control-allow-origin",
    "access-control-allow-methods",
    "access-control-allow-headers",
    "access-control-max-age",
    "vary",
)


@dataclass(frozen=True)
class Caso:
    nombre: str
    metodo: str
    ruta: str
    cabeceras: dict[str, str] = field(default_factory=dict)
    cuerpo: bytes | None = None
    # El estado que deben dar LAS DOS: sin esto, dos API caídas por igual (o dos 503 de Cloudflare) saldrían «idénticas».
    esperado: int = 200


def reserva(**cambios: str) -> bytes:
    datos = {
        "opcion": "manicura-rusa-m",
        "inicio": "2026-11-03T09:00:00.000Z",
        "nombre": "Prueba Humo",
        "telefono": "611 22 33 44",
        "email": "humo@example.com",
        "clave": "0f8fad5b-d9cb-469f-a165-70867728950e",
        "turnstile": "XXXX.DUMMY.TOKEN.XXXX",
    }
    datos.update(cambios)
    return json.dumps(datos).encode()


def casos(con_google: bool) -> list[Caso]:
    web = {"origin": ORIGEN}
    json_web = {"origin": ORIGEN, "content-type": "application/json"}
    lista = [
        Caso("salud", "GET", "/salud"),
        Caso("dias sin Origin", "GET", "/dias?opcion=manicura-rusa-m", esperado=403),
        Caso("dias de otro origen", "GET", "/dias?opcion=manicura-rusa-m", {"origin": "https://evil.example"}, esperado=403),
        Caso("dias con barra final", "GET", "/dias?opcion=manicura-rusa-m", {"origin": ORIGEN + "/"}, esperado=403),
        Caso("dias opcion inexistente", "GET", "/dias?opcion=nada", web, esperado=400),
        Caso("dias opcion no reservable", "GET", "/dias?opcion=manicura-rusa-xl-xxl", web, esperado=400),
        Caso("horas sin fecha", "GET", "/horas?opcion=manicura-rusa-m", web, esperado=400),
        Caso("horas fecha mal escrita", "GET", "/horas?opcion=manicura-rusa-m&fecha=2026-11-7", web, esperado=400),
        Caso("horas opcion inexistente", "GET", "/horas?opcion=nada&fecha=2026-11-07", web, esperado=400),
        Caso(
            "preflight de reservas",
            "OPTIONS",
            "/reservas",
            {"origin": ORIGEN, "access-control-request-method": "POST", "access-control-request-headers": "content-type"},
            esperado=204,
        ),
        Caso(
            "preflight de otro origen",
            "OPTIONS",
            "/reservas",
            {"origin": "https://evil.example", "access-control-request-method": "POST"},
            esperado=403,
        ),
        Caso("reserva sin Origin", "POST", "/reservas", {"content-type": "application/json"}, reserva(), esperado=403),
        Caso("reserva JSON roto", "POST", "/reservas", json_web, b"{roto", esperado=400),
        Caso("reserva de mas de 16 KiB", "POST", "/reservas", json_web, reserva(nombre="a" * 16 * 1024), esperado=413),
        Caso("reserva opcion no reservable", "POST", "/reservas", json_web, reserva(opcion="manicura-rusa-xl-xxl"), esperado=400),
        Caso("reserva email invalido", "POST", "/reservas", json_web, reserva(email="no-es-un-email"), esperado=400),
        Caso("reserva sin clave", "POST", "/reservas", json_web, reserva(clave=""), esperado=400),
        # 403 «verificacion»: Turnstile rechaza el token antes del candado y de Google (nunca se crea nada).
        Caso("reserva con Turnstile que no pasa", "POST", "/reservas", json_web, reserva(), esperado=403),
    ]
    if con_google:
        # Un sábado dentro de la ventana de 30 días (abre de 10:00 a 14:00).
        hoy = dt.date.today()
        sabado = hoy + dt.timedelta(days=(5 - hoy.weekday()) % 7 or 7)
        lista += [
            Caso("dias validos", "GET", "/dias?opcion=manicura-rusa-m", web),
            Caso("horas validas", "GET", f"/horas?opcion=manicura-rusa-m&fecha={sabado.isoformat()}", web),
        ]
    return lista


def pedir(base: str, caso: Caso) -> tuple[int, object, dict[str, str | None]]:
    """Estado, cuerpo y cabeceras; un fallo de conexión cuenta como estado 0 con el error en el cuerpo."""
    try:
        return pedir_o_fallar(base, caso)
    except (OSError, http.client.HTTPException) as error:
        return 0, f"{type(error).__name__}: {error}", dict.fromkeys(CABECERAS)


def pedir_o_fallar(base: str, caso: Caso) -> tuple[int, object, dict[str, str | None]]:
    url = urllib.parse.urlsplit(base)
    clase = http.client.HTTPSConnection if url.scheme == "https" else http.client.HTTPConnection
    conexion = clase(url.netloc, timeout=30)
    try:
        conexion.request(caso.metodo, url.path.rstrip("/") + caso.ruta, body=caso.cuerpo, headers=caso.cabeceras)
        respuesta = conexion.getresponse()
        crudo = respuesta.read()
        cabeceras = {nombre: respuesta.getheader(nombre) for nombre in CABECERAS}
        try:
            cuerpo: object = json.loads(crudo) if crudo else None
        except ValueError:
            cuerpo = crudo.decode(errors="replace")[:200]
        return respuesta.status, cuerpo, cabeceras
    finally:
        conexion.close()


def comparar(ts: str, rust: str, caso: Caso) -> list[str]:
    a, b = pedir(ts, caso), pedir(rust, caso)
    if a != b and caso.nombre in {"dias validos", "horas validas"}:
        time.sleep(2)  # una vez: cambio de minuto o caché recién vaciada en una de las dos
        a, b = pedir(ts, caso), pedir(rust, caso)
    diferencias = []
    for lado, (estado, cuerpo, _) in (("TS", a), ("Rust", b)):
        if estado != caso.esperado:
            diferencias.append(f"{lado} dio {estado} y se esperaba {caso.esperado}: {json.dumps(cuerpo)[:200]}")
    if a[0] != b[0]:
        diferencias.append(f"estado: TS {a[0]} · Rust {b[0]}")
    if a[1] != b[1]:
        diferencias.append(f"cuerpo: TS {json.dumps(a[1])[:300]} · Rust {json.dumps(b[1])[:300]}")
    for nombre in CABECERAS:
        if a[2][nombre] != b[2][nombre]:
            diferencias.append(f"{nombre}: TS {a[2][nombre]!r} · Rust {b[2][nombre]!r}")
    resumen = f"{a[0]} {json.dumps(a[1])[:80]}" if not diferencias else "DIFERENTE"
    print(f"{'OK ' if not diferencias else 'MAL'} {caso.metodo:7} {caso.nombre}: {resumen}")
    for diferencia in diferencias:
        print(f"      {diferencia}")
    return diferencias


def main() -> int:
    argumentos = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    argumentos.add_argument("--ts", required=True, help="base de la API de TS, p. ej. http://127.0.0.1:8081")
    argumentos.add_argument("--rust", required=True, help="base de la API de Rust, p. ej. http://127.0.0.1:8080")
    argumentos.add_argument("--con-google", action="store_true", help="añade /dias y /horas válidos (leen Google)")
    opciones = argumentos.parse_args()
    fallos = sum(bool(comparar(opciones.ts, opciones.rust, caso)) for caso in casos(opciones.con_google))
    total = len(casos(opciones.con_google))
    print(f"\n{total - fallos} de {total} casos idénticos entre TS y Rust")
    return 1 if fallos else 0


if __name__ == "__main__":
    sys.exit(main())
