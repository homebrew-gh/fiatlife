# FiatLife StartOS package (2.x)

Runs the FiatLife server ([`server/`](../../server/), on the shared `homebrew-server` crate) as a
`.s9pk` for **StartOS 0.4.x**. The server serves the web app (`npm run build:server` in
`apps/web/web`) and keeps its data folder at `/data/server` on the `main` volume.

- **Addresses:** the package reads every address StartOS gives the Web UI and passes them to the server
  (`FIATLIFE_PUBLIC_URL`, `FIATLIFE_ALSO_URLS`), restarting it when they change.
- **Actions:** Create First Account, Choose Link Address (which address links use), Reset an Account,
  Remove Old Key (0.4's `state.json` and `cookie.key`, which the upgrade leaves in place).
- **Backups** snapshot the database first and restore through `fiatlife restore`, which makes every
  device reload.
- **Mempool** is used for the BTC price when installed. There is no relay dependency.

Releases are built on GitHub: see [`docs/RELEASE_GUIDE.md`](../../docs/RELEASE_GUIDE.md).

## Prereqs

1. **start-cli** 0.4+: [packaging guide](https://docs.start9.com/packaging/0.4.0.x/environment-setup.html)
2. **Node.js 20+**, npm, Docker
3. **squashfs-tools** and **squashfs-tools-ng** (`mksquashfs`, `tar2sqfs`)

```bash
sudo apt install squashfs-tools squashfs-tools-ng
```

## Build

Builds the site on the host, then a local image (the server compiles inside it, on the Rust version
`server/rust-toolchain.toml` pins), so `docker buildx` isn't needed:

```bash
cd packages/start9
npm ci
make x86-import    # → fiatlife_x86_64.s9pk (make arm-import on an arm machine)
make verify
scripts/test-image.sh   # runs the image on made-up data: addresses, import, backup, restore
```

## Sideload

StartOS → **Sideload** → upload `fiatlife_x86_64.s9pk` (or `_aarch64` on Pi hardware).

StartOS treats a sideload as an update only when the version is higher than the installed one, and only
when it is signed by the same developer key. For a package-only change, raise the number after the colon
in `startos/versions/current.ts` (`2.0.0:0` → `2.0.0:1`). Don't add a file under `other` unless that
version has a migration of its own.

## Layout

| Path | Purpose |
|------|---------|
| `startos/` | TypeScript SDK (manifest, main, actions, interfaces) |
| `image/` | Image that builds and runs the server and serves the built site |
| `scripts/` | Host-build and local-image pack helpers |
| `instructions.md` | Shown at install time |
