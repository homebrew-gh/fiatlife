# Releasing FiatLife

One release holds the StartOS package (x86_64 and aarch64) and the Android app, built on GitHub by
[`.github/workflows/release.yml`](../.github/workflows/release.yml). It only runs when someone starts it.

## Publish

1. Raise the version (below) in a pull request and merge it to `main`, with CI green.
2. On GitHub: **Actions → Release → Run workflow**, on `main`.
   - **Include the Android app**: untick to publish the package alone.
   - **Release notes**: blank lists the merged pull requests.
3. If every build succeeds, it tags `v<version>` and publishes the files with a `SHA256SUMS`. If
   anything fails, nothing is tagged or published.

Until the Android app moves to the server (M6), leave it unticked: today's app talks to relays and
can't open what the new package keeps. The version check also refuses it, because the app is still 1.x.

## Version

One number covers the release. The workflow refuses to run if these differ or the tag exists
(`scripts/release-version.sh true` checks it here):

| Where | What to change |
|---|---|
| `server/Cargo.toml` (and `Cargo.lock`) | `version` |
| `docs/openapi.json` | `info.version` |
| `apps/web/web/package.json` (and its lock file) | `version` |
| `packages/start9/startos/versions/current.ts` | `version: 'X.Y.Z:0'` and the release notes |
| `app/build.gradle.kts` | `versionName`, and `versionCode` + 1 |

## Secrets, set once

GitHub: **Settings → Secrets and variables → Actions**. Only the owner can add these.

| Secret | What it is |
|---|---|
| `FIATLIFE_STARTOS_DEV_KEY` | All of `~/.startos/developer.key.pem` from the computer the installed package was built on. StartOS refuses an update signed by another key. |
| `FIATLIFE_RELEASE_KEYSTORE_BASE64` | The Android release keystore, from `base64 -w0 fiatlife-release.jks` |
| `FIATLIFE_RELEASE_STORE_PASSWORD` | Its password |
| `FIATLIFE_RELEASE_KEY_ALIAS` | The key's alias |
| `FIATLIFE_RELEASE_KEY_PASSWORD` | The key's password |

**The Android key has to be new.** APKs so far (1.0.0, 1.1.0) were signed with the computer's Android
*debug* key, whose password is public, so the workflow refuses it. Make one with:

```bash
keytool -genkeypair -v -keystore fiatlife-release.jks -alias fiatlife -keyalg RSA -keysize 4096 -validity 10000
```

Keep the file and its password backed up somewhere safe and out of the repo: without them the app can
never be updated again, only replaced. Android won't update an app across keys, so the first release with
the new key means uninstalling the old app once. Its data is on the server by then (and on the relays).

## By hand

```bash
cd packages/start9 && npm ci && make x86-import
```
