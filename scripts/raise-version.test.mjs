// node --test scripts/
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, beforeEach, test } from 'node:test'

const repo = join(dirname(fileURLToPath(import.meta.url)), '..')
const FILES = [
  'server/Cargo.toml', 'server/Cargo.lock', 'server/src/schema.rs', 'docs/openapi.json', 'app/build.gradle.kts',
  'apps/web/web/package.json', 'apps/web/web/package-lock.json', 'packages/start9/startos/versions/current.ts',
  'scripts/release-version.sh', 'scripts/raise-version.mjs',
]
let dir, now
const git = (...a) => execFileSync('git', a, { cwd: dir, encoding: 'utf8' }).trim()
const read = (f) => readFileSync(join(dir, f), 'utf8')
const commit = (...messages) => git('commit', '-q', '--allow-empty', '-a', ...messages.flatMap((m) => ['-m', m]))
const raise = (part, notes = '') =>
  execFileSync('node', ['scripts/raise-version.mjs', part], { cwd: dir, encoding: 'utf8', env: { ...process.env, NOTES: notes }, stdio: 'pipe' })
/** What the release workflow reads; it fails if any version was missed. */
const checked = () => execFileSync('bash', ['scripts/release-version.sh', 'true'], { cwd: dir, encoding: 'utf8', stdio: 'pipe' })
const code = () => Number(/versionCode = (\d+)/.exec(read('app/build.gradle.kts'))[1])
/** The notes as StartOS reads them, so a stray quote is caught. */
const notes = () => new Function(`return ${/en_US:\s*('(?:[^'\\]|\\.)*')/.exec(read('packages/start9/startos/versions/current.ts'))[1]}`)()
const next = (i) => now.map((n, k) => (k < i ? n : k === i ? n + 1 : 0)).join('.')

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), 'raise-'))
  for (const f of FILES) cpSync(join(repo, f), join(dir, f), { recursive: true })
  now = /^version = "(.*)"/m.exec(read('server/Cargo.toml'))[1].split('.').map(Number)
  git('init', '-q')
  git('config', 'user.name', 'Test')
  git('config', 'user.email', 'test@example.com')
  git('config', 'commit.gpgsign', 'false')
  git('add', '.')
  commit('Start')
})
afterEach(() => rmSync(dir, { recursive: true, force: true }))

test('a version that was never released is kept as it is', () => {
  raise('patch')
  assert.equal(git('status', '--porcelain'), '')
  assert.match(checked(), new RegExp(`^version=${now.join('.')}$`, 'm'))
})

for (const [i, part] of ['major', 'minor', 'patch'].entries()) {
  test(`${part}: every file gets the new version`, () => {
    git('tag', `v${now.join('.')}`)
    const before = code()
    raise(part)
    assert.match(checked(), new RegExp(`^version=${next(i)}$`, 'm'))
    assert.equal(code(), before + 1)
    assert.ok(read('server/Cargo.lock').includes(`name = "fiatlife"\nversion = "${next(i)}"`))
    const lock = JSON.parse(read('apps/web/web/package-lock.json'))
    assert.deepEqual([lock.version, lock.packages[''].version], [next(i), next(i)])
  })
}

test('the notes list the merged pull requests, before the older notes', () => {
  git('tag', `v${now.join('.')}`)
  const old = notes()
  commit('Merge pull request #90 from someone/branch', "Show a bill's \\ due date")
  commit('Squashed change (#91)')
  commit('A commit of its own')
  raise('patch')
  assert.equal(notes(), `${next(2)}: Show a bill's \\ due date. Squashed change. ${old}`)
})

test('notes typed by hand are used instead', () => {
  git('tag', `v${now.join('.')}`)
  commit('Squashed change (#91)')
  raise('patch', "Fixes the 'Paid' button.\n$& $1 stay as typed")
  assert.ok(notes().startsWith(`${next(2)}: Fixes the 'Paid' button. $& $1 stay as typed. ${now[0]}.`))
})

test('a database change adds the warning to back up', () => {
  git('tag', `v${now.join('.')}`)
  writeFileSync(join(dir, 'server/src/schema.rs'), `${read('server/src/schema.rs')}\n// id: "fiatlife_9999",\n`)
  commit('Squashed change (#91)')
  raise('minor')
  assert.ok(notes().startsWith(`${next(1)}: Back up before updating: ${now.join('.')} cannot open the data afterwards. Squashed change. `))
})

test('an unknown part changes nothing', () => {
  git('tag', `v${now.join('.')}`)
  assert.throws(() => raise('huge'))
  assert.equal(git('status', '--porcelain'), '')
})
