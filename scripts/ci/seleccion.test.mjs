import { test } from 'node:test'
import { spawnSync } from 'node:child_process'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { selectScope } from '../../.harness/ci-scope.mjs'
import { argumentos } from './seleccion.mjs'

const mapa = JSON.parse(readFileSync(new URL('./mapa.json', import.meta.url)))
const plan = (rutas, evento = 'pull_request') => selectScope(mapa, rutas, { event: evento })
test('una prueba de horario usa Vitest con el humo y la familia', () => {
  const ruta = 'src/lib/horario.test.ts'
  assert.equal(plan([ruta]).mode, 'affected')
  assert.deepEqual(argumentos(plan([ruta])), [
    'exec',
    'vitest',
    'run',
    ...new Set([...mapa.smoke, ruta]),
  ])
})
test('los cambios de código, CI, reserva y todos los eventos integradores son completos', () => {
  for (const ruta of [
    'src/lib/horario.ts',
    'src/lib/citas/nueva.ts',
    'api/src/app.ts',
    '.github/workflows/deploy-pages.yml',
    'x',
  ]) {
    assert.equal(plan([ruta]).mode, 'full')
  }
  for (const evento of ['push', 'schedule', 'workflow_dispatch']) {
    assert.deepEqual(argumentos(plan(['src/lib/horario.test.ts'], evento)), ['test'])
  }
})
test('un test ausente activa la suite entera', () => {
  assert.deepEqual(argumentos({ mode: 'affected', tests: ['src/lib/ausente.test.ts'] }), ['test'])
})

test('las familias ordinarias no reservan la imagen de citas ni publican en Pages', () => {
  const imagen = readFileSync('.github/workflows/api-image.yml', 'utf8')
  const filtroPR = imagen.split('  pull_request:\n')[1].split('  workflow_dispatch:')[0]
  for (const familia of mapa.families) {
    for (const ruta of familia.paths) assert.ok(filtroPR.includes("      - '!" + ruta + "'"))
  }
  const pages = readFileSync('.github/workflows/deploy-pages.yml', 'utf8')
  assert.doesNotMatch(pages, /^  (pull_request|schedule):/m)
  assert.match(pages, /name: github-pages/)
  const ci = readFileSync('.github/workflows/harness-ci.yml', 'utf8')
  assert.doesNotMatch(ci, /deploy-pages|upload-pages-artifact|pages: write|id-token: write/)
  for (const job of ['mutacion', 'auditoria', 'python-example', 'node-example']) {
    const bloque = ci.split('\n  ' + job + ':\n')[1].split(/\n  [\w-]+:\n/)[0]
    assert.match(bloque, /needs: root-harness/)
    assert.match(bloque, /if: needs.root-harness.outputs.modo == 'full'/)
  }
  assert.match(ci, /bin\/harness mutate/)
  assert.match(ci, /run: pnpm build/)
  assert.match(ci, /run: pnpm audit --audit-level high/)
  assert.match(ci, /needs: \[root-harness, python-example, node-example, mutacion, auditoria\]/)
})

test('una salida vacía o inesperada del arnés hace fallar el trabajo', () => {
  const ci = readFileSync('.github/workflows/harness-ci.yml', 'utf8')
  const comando = ci.match(/MODO: \$\{\{ steps.pruebas.outputs.modo \}\}\n        run: (.+)/)?.[1]
  assert.ok(comando)
  for (const [modo, estado] of [
    ['', 1],
    ['desconocido', 1],
    ['full', 0],
    ['affected', 0],
  ]) {
    assert.equal(spawnSync('bash', ['-c', comando], { env: { MODO: modo } }).status, estado)
  }
})
