/**
 * Spike «Laravel Rust»: exporta a JSON los datos que el backend comparte con la web, para que el crate `dominio` los
 * incruste con `include_str!` sin duplicarlos a mano. Fuentes: `src/lib/citas/catalogo-datos.ts` (el catálogo) y
 * `src/lib/site.ts` (nombre, dirección, teléfono y horario del salón).
 *
 * Uso, desde la raíz del repo:
 *   node --experimental-strip-types --disable-warning=ExperimentalWarning spike/laravel-rust/tools/exportar-datos.ts
 *
 * La CI del spike lo vuelve a ejecutar y hace `git diff --exit-code`: si la web cambia el catálogo o el NAP y el JSON no
 * se regenera, falla (deriva).
 */
import { writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

import { CATALOGO_CITAS } from '../../../src/lib/citas/catalogo-datos.ts'
import { DIRECCION, HORARIO, NOMBRE, TELEFONO } from '../../../src/lib/site.ts'

const destino = join(dirname(fileURLToPath(import.meta.url)), '..', 'crates', 'dominio', 'datos')

function escribir(nombre: string, datos: unknown): void {
  writeFileSync(join(destino, nombre), `${JSON.stringify(datos, null, 2)}\n`)
}

escribir('catalogo.json', CATALOGO_CITAS)
escribir('negocio.json', {
  nombre: NOMBRE,
  direccion: DIRECCION,
  telefono: TELEFONO.legible,
  horario: HORARIO,
})
