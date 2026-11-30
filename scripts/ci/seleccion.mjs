import { appendFileSync, realpathSync, statSync } from 'node:fs'
import { execFileSync } from 'node:child_process'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { run } from '../../.harness/ci-scope.mjs'

function esPrueba(ruta) {
  if (typeof ruta !== 'string' || !/^src\/lib\/[a-z0-9-]+\.test\.ts$/.test(ruta)) return false
  try {
    return realpathSync(ruta) === resolve(ruta) && statSync(ruta).isFile()
  } catch {
    return false
  }
}

export function argumentos(plan) {
  if (plan.mode === 'affected' && plan.tests.length && plan.tests.every(esPrueba)) {
    return ['exec', 'vitest', 'run', ...plan.tests]
  }
  return ['test']
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const env = process.env
  const evento = env.GITHUB_ACTIONS === 'true' ? env.GITHUB_EVENT_NAME : 'local'
  const plan = run([
    '--event',
    evento || 'local',
    '--base',
    env.PR_BASE || 'none',
    '--head',
    env.PR_HEAD || 'none',
    '--config',
    'scripts/ci/mapa.json',
  ])
  const args = argumentos(plan)
  console.log(JSON.stringify({ motivo: plan.reason, argumentos: args }))
  if (env.GITHUB_ACTIONS === 'true' && env.GITHUB_OUTPUT) {
    appendFileSync(env.GITHUB_OUTPUT, 'modo=' + (args.length === 1 ? 'full' : 'affected') + '\n')
  }
  if (process.argv[2] !== 'plan') execFileSync('pnpm', args, { stdio: 'inherit' })
}
