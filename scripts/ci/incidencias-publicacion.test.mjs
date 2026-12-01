import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const workflow = (archivo) => readFileSync('.github/workflows/' + archivo + '.yml', 'utf8')

test('el observador recibe los dos workflows de publicación al terminar en main', () => {
  const aviso = workflow('incidencias-publicacion')
  const productores = ['api-image', 'deploy-pages'].map(
    (archivo) => workflow(archivo).match(/^name: (.+)$/m)[1],
  )
  const nombres = aviso.match(/^    workflows: \[(.+)\]$/m)[1].split(', ')
  assert.deepEqual(nombres.sort(), productores.sort())
  assert.match(aviso, /types: \[completed\]/)
  assert.match(aviso, /branches: \[main\]/)
  assert.match(aviso, /github\.event\.workflow_run\.event == 'push'/)
})

test('el observador comunica el resultado y el intento originales al reportero compartido', () => {
  const aviso = workflow('incidencias-publicacion')
  assert.match(aviso, /WORKFLOW: \$\{\{ github\.event\.workflow_run\.name \}\}/)
  assert.match(aviso, /RUN_URL: \$\{\{ github\.event\.workflow_run\.html_url \}\}/)
  assert.match(aviso, /ATTEMPT: \$\{\{ github\.event\.workflow_run\.run_attempt \}\}/)
  assert.match(aviso, /workflow_run\.conclusion == 'success' && 'success' \|\| 'failure'/)
  assert.match(aviso, /node \.harness\/ci-report\.mjs .*--attempt "\$ATTEMPT" --status "\$STATUS"/)
})
