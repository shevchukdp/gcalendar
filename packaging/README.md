# Packaging

Windows packaging and (future) auto-updater setup for gcalendar.

## Files

| File | Purpose |
|---|---|
| `packaging/installer.iss` | InnoSetup 6 script. Installs the staged Tauri GUI shell files (`gcalendar.exe`, `README.md`, `LICENSE`, plus `deskband11lib.dll` when present via `skipifsourcedoesntexist`) into the Program Files folder, creates a **Start Menu** shortcut "gcalendar", offers an **optional Desktop icon** (task on the wizard), installs a per-user uninstaller, and displays as **gcalendar** (publisher **gcalendar**, with `AppVersion` resolved from the root `Cargo.toml` and passed via `/DAppVersion` at release time). |
| `scripts/build-installer.ps1` | Driver script: resolves the version (root `Cargo.toml`, same logic as `package.ps1`), locates the staged folder, finds `ISCC.exe` on `PATH` (clear error if missing), compiles the installer with `/DStagedir` + `/DAppVersion`, and writes `release\gcalendar-<version>-win-x64-setup.exe`. It never builds the release binary - it consumes what `scripts/package.ps1` staged. |
| `src-tauri/tauri.conf.json` → `plugins.updater` | Tauri v2 updater endpoint + public key, **wired but inactive** (see below). Note: in Tauri v2 the updater config lives under the top-level `plugins` map (the updater is a plugin); there is no `bundle.updater` field - the build rejects it. |

## Building the installer

Prerequisites: InnoSetup 6 (`ISCC.exe` on PATH) and a staged release folder.

```powershell
# 1. Build GM3 frontend + Tauri shell and stage the release package
#    (gcalendar.exe + deskband11lib.dll when built + README.md + LICENSE)
powershell -ExecutionPolicy Bypass -File scripts\package.ps1

# 2. Build the setup exe
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
```

Result: `release\gcalendar-<version>-win-x64-setup.exe` (version resolved from root `Cargo.toml`).

Manual (no script):

```powershell
ISCC /DStagedir=release\gcalendar-<version>-win-x64 /DAppVersion=<version> packaging\installer.iss
```

`/DStagedir` is the `#define` placeholder the script reads; without it the
script falls back to the default repo-root path
`release\gcalendar-<version>-win-x64`.

Notes:

- `AppId` in `installer.iss` is fixed so upgrades and the uninstaller keep
  working across versions - do not change it.
- The installer requires x64 Windows (`ArchitecturesInstallIn64BitMode`).

## Tauri updater (status: wired, not active)

`src-tauri/tauri.conf.json` already contains the Tauri v2 updater block,
under the top-level `plugins` map (in v2 the updater is a plugin - there is
no `bundle.updater` field):

```json
"plugins": {
  "updater": {
    "endpoints": [
      "https://github.com/shevchukdp/gcalendar/releases/latest/download/gcalendar-update-{{target}}-{{arch}}.json"
    ],
    "pubkey": "PLACEHOLDER_REPLACE_WITH_OUTPUT_OF_cargo_tauri_signer_generate__not_a_real_key"
  }
}
```

The endpoint follows the established Tauri GitHub pattern: `{{target}}` and
`{{arch}}` (double braces) are replaced at runtime (e.g.
`windows-x86_64`), and the JSON asset the endpoint serves contains the
version, the release URL for the actual installer, and the signature. **No real key exists yet - the `pubkey` value above is a
clearly-marked placeholder, not a key.** Until a real key is set, any update
check fails signature verification and no updates can be applied.

### Activation steps (when we actually ship updates)

1. **Generate a keypair** (Tauri CLI v2, one-time):

   ```powershell
   cargo tauri signer generate -w .\tauri.key
   ```

   This creates the private key `tauri.key` and prints the **public key**
   (a `dW50cnVzdGVk...` string). Keep `tauri.key` as a GitHub Actions secret
   (`TAURI_SIGNING_PRIVATE_KEY`); never commit it.

2. **Paste the public key** into `src-tauri/tauri.conf.json` →
   `plugins.updater.pubkey` (replacing the placeholder). Commit that file -
   the public key is safe to publish; it only verifies signatures.

3. **Publish an update asset per release.** For a new version, Tauri builds a
   `.tar.gz` of the app and you sign it:

   ```powershell
   cargo tauri signer sign target\release\gcalendar-shell_win-x86_64\gcalendar-shell.tar.gz
   ```

   which produces the matching `.sig`. Upload to the GitHub release as:

   - `gcalendar-update-windows-x86_64.json` - the update manifest (version,
     `url` pointing at the installer asset, `signature` from the `.sig`)
   - the signed `.tar.gz` installer/update payload

   (With `@tauri-apps/cli`, this is what `tauri build` + the updater docs'
   "creating the update manifest" step produce, or a small script in CI.)

4. **Add `app` to `bundle.targets`** in `tauri.conf.json` so `tauri build`
   emits the `.tar.gz` the updater downloads (currently only `nsis` is
   enabled - the InnoSetup installer above is the manual distribution path).

5. Ship the Tauri app binary with an updater trigger
   (`tauri::updater::Updater::builder().check()`) so the shell actually
   checks the endpoint.

Until all of the above is done, this repo ships via the manual route only:
the zip from `package.ps1` and the InnoSetup installer above.
