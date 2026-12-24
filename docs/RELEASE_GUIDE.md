# Releasing FiatLife

One release holds the StartOS package (x86_64 and aarch64) and the Android app, built on GitHub by
[`.github/workflows/release.yml`](../.github/workflows/release.yml). It only runs when someone starts it.

## Publish

1. Merge what goes in to `main`, with CI green.
2. On GitHub: **Actions → Release → Run workflow**, on `main`.
   - **Which part of the version to raise**: patch for fixes, minor for new features, major for a break. The
     workflow raises it everywhere (below) and commits that to `main` as "Release X.Y.Z".
   - **Include the Android app**: untick to publish the package alone.
   - **Release notes**: blank lists the merged pull requests. They go on the release page and in the
     StartOS package. A new table in `server/src/schema.rs` adds a line to back up first.
3. If every build succeeds, it tags `v<version>` and publishes the files with a `SHA256SUMS`. If
   anything fails, nothing is tagged or published; fix it and run it again, and it uses the version it
   already raised.

To word the StartOS notes yourself, raise the version in a pull request instead
(`node scripts/raise-version.mjs minor`, then edit the notes). A version on `main` that has no tag yet is
released as it is, whatever part you pick. Going back to an older version is blocked by a change in
homebrew-server's own tables too, which the script doesn't see: say so in the notes.

The Android app and the package belong together from 2.0.0: older apps talk to relays and can't open what
the new package keeps. Leave the app unticked until its four secrets (below) are set.

## Version

One number covers the release. `scripts/raise-version.mjs` changes it in all of these. The workflow refuses to run if these differ or the tag exists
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
| `FIATLIFE_RELEASE_KEYSTORE_BASE64` | The Android release keystore, from `base64 -w0 yeschef.jks` |
| `FIATLIFE_RELEASE_STORE_PASSWORD` | Its password |
| `FIATLIFE_RELEASE_KEY_ALIAS` | The key's alias |
| `FIATLIFE_RELEASE_KEY_PASSWORD` | The key's password |

**The Android key is the one all the homebrew apps share**, `yeschef.jks`, which also signs YesChef and CypherLog.
APKs so far (1.0.0, 1.1.0) were signed with the computer's Android *debug* key, whose password is public, so the
workflow refuses it.

Keep the file and its password backed up somewhere safe and out of the repo: without them the app can
never be updated again, only replaced. Android won't update an app across keys, so the first release with
the new key means uninstalling the old app once. Its data is on the server by then (and on the relays).

**Before uninstalling:** if you ever signed in to the old app by pasting your secret key (nsec) instead of using
Amber, the app may hold the only copy. Uninstalling deletes it, so save it in a signer first.

## By hand

```bash
cd packages/start9 && npm ci && make x86-import
```
