// Raise the version everywhere it is kept, and add release notes for it to the StartOS package.
// Usage: NOTES='what is new' node scripts/raise-version.mjs patch|minor|major
//
// If the version here was never released (it has no tag), it is kept as it is: a pull request prepared
// it, or the last release raised it and then failed. Without NOTES, the notes list the pull requests
// merged since the last release. scripts/release-version.sh checks the result.
import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const git = (...a) => execFileSync('git', a, { cwd: root, encoding: 'utf8' })
const read = (f) => readFileSync(join(root, f), 'utf8')

const part = ['major', 'minor', 'patch'].indexOf(process.argv[2])
if (part < 0) throw new Error('Say which part to raise: patch, minor or major.')

const old = /^version = "(\d+\.\d+\.\d+)"$/m.exec(read('server/Cargo.toml'))?.[1]
if (!old) throw new Error('server/Cargo.toml has no version like 1.2.3.')
if (!git('tag', '--list', `v${old}`).trim()) {
  console.log(`${old} has not been released yet, so it stays.`)
  process.exit()
}
const version = old.split('.').map((n, i) => (i < part ? n : i === part ? Number(n) + 1 : 0)).join('.')

/** Titles of what was merged since the last release: merge commits keep theirs in the body. */
function merged() {
  const log = git('log', '--first-parent', '--reverse', '--format=%s%n%b%x00', `v${old}..HEAD`)
  return log.split('\0').flatMap((c) => {
    const [subject, ...body] = c.trim().split('\n')
    if (subject.startsWith('Merge pull request #')) return body.find((l) => l.trim()) ?? []
    return / \(#\d+\)$/.test(subject) ? subject.replace(/ \(#\d+\)$/, '') : []
  })
}
const migrations = (sql) => new Set(sql.match(/id: "fiatlife_\d+"/g))
const before = migrations(git('show', `v${old}:server/src/schema.rs`))
const newData = [...migrations(read('server/src/schema.rs'))].some((m) => !before.has(m))

const sentence = (s) => s.replace(/\s+/g, ' ').trim().replace(/([^.!?])$/, '$1.')
const typed = sentence(process.env.NOTES ?? '')
const news = typed || merged().map(sentence).join(' ') || 'Small fixes.'
const backup = newData ? `Back up before updating: ${old} cannot open the data afterwards. ` : ''
const notes = `${version}: ${backup}${news} `.replace(/[\\']/g, '\\$&')

const edits = [
  ['server/Cargo.toml', /^(version = ")[^"]+/m],
  ['server/Cargo.lock', /(name = "fiatlife"\nversion = ")[^"]+/],
  ['docs/openapi.json', /^( {4}"version": ")[^"]+/m],
  ['apps/web/web/package.json', /^( {2}"version": ")[^"]+/m],
  ['apps/web/web/package-lock.json', /^( {2}"version": ")[^"]+/m],
  ['apps/web/web/package-lock.json', /("name": "fiatlife-web",\n {6}"version": ")[^"]+/],
  ['app/build.gradle.kts', /(versionName = ")[^"]+/],
  ['app/build.gradle.kts', /(versionCode = )(\d+)/, (_, a, n) => a + (Number(n) + 1)],
  ['packages/start9/startos/versions/current.ts', /( version: ')[^:']+:\d+/, (_, a) => `${a}${version}:0`],
  ['packages/start9/startos/versions/current.ts', /(en_US:\s*')/, (_, a) => a + notes],
]
const files = new Map()
for (const [file, at, to = (_, a) => a + version] of edits) {
  const text = files.get(file) ?? read(file)
  if (!at.test(text)) throw new Error(`Could not find the version or notes in ${file}.`)
  files.set(file, text.replace(at, to))
}
for (const [file, text] of files) writeFileSync(join(root, file), text)
console.log(`Raised ${old} to ${version}.`)
