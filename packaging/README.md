# Packaging

Release packaging scripts, icon verification, OS context-menu hooks, and desktop/installer metadata for GrammarCraft (`ai.storyteller.grammarcraft`).

| Path | What |
|---|---|
| `env.sh` | Shared build/version environment (`ROOT`, `VERSION` read from `Cargo.toml` `[workspace.package] version` with `GRAMMARCRAFT_VERSION` override, `DIST`, `GRAMMARCRAFT_BUILD_SHA`, `GRAMMARCRAFT_BUILD_DATE`, `CARGO_TARGET_DIR`, `APP_ID`, `copy_docs` tolerating missing `CRAFT_FONTS_DIR`) |
| `check-icons.sh` | Verifies hicolor PNG IHDR sizes (`16`..`512`), scalable SVG, `1024x1024` padded PNG, and multi-resolution `.ico` |
| `linux/package.sh`, `linux/verified-download.sh`, `linux/nfpm.yaml`, `linux/postinst.sh` | Builds and stages `.tar.gz`, `.deb`/`.rpm` (`nfpm`), and `.AppImage` |
| `linux/flatpak-bundle.sh`, `linux/flatpak/ai.storyteller.grammarcraft.bundle.yml` | Repackages the release Linux tarball into a `.flatpak` bundle and smoke-tests `grammarcraft-cli --version` |
| `linux/ai.storyteller.grammarcraft.{desktop,metainfo.xml.in,mime.xml}` | FreeDesktop entry, AppStream metadata, and MIME type definitions |
| `linux/ai.storyteller.grammarcraft.quick-review.desktop`, `linux/install-quick-review.sh` | User-scoped Quick Review desktop entry (`--quick-review --from-clipboard` + `ReviewFile` action `--quick-review --file %f`), KDE Dolphin ServiceMenu, and GNOME Files (Nautilus) user script installer (`--uninstall` supported, no root required) |
| `linux/install-daemon.sh`, `linux/grammarcraft-api.service.in` | Idempotent `systemd --user` installer and unit template for the local HTTP proofreading daemon (`grammarcraft-cli api` on `127.0.0.1:47891` with a `chmod 600` Bearer token and automatic ONNX specialist discovery; no root required) |
| `windows/package.ps1`, `windows/check-icons.ps1`, `windows/check-install-policy.ps1` | Builds, validates PE subsystem headers (`grammarcraft.exe` GUI subsystem 2, `grammarcraft-cli.exe` console subsystem 3), and stages WiX v5 `.msi`, portable `.zip`, and symbols `.zip` |
| `windows/grammarcraft.wxs`, `windows/grammarcraft.en-us.wxl`, `windows/install-policy.{json,wxi}`, `windows/symbols.txt` | WiX v5 installer, install policy, and symbol packaging definitions |
| `windows/sign.ps1` | Authenticode signing (no-op with warning when signing secrets are unset in `dry-run`) |
| `windows/register-context-menu.ps1` | Per-user Windows Explorer context menu registration under `HKCU:\Software\Classes\*\shell\GrammarCraftQuickReview` (`-Uninstall` and global shortcut instructions supported, no admin required) |

## Local HTTP Daemon (`systemd --user`)

Linux users—especially **Snap Firefox** and **Flatpak browser** users where Native Messaging is sandboxed—can run `grammarcraft-cli api` as a background `systemd --user` service bound strictly to loopback (`127.0.0.1:47891`):

```bash
# Install (or update) and start grammarcraft-api.service (idempotent, no root)
packaging/linux/install-daemon.sh

# Preview planned paths, rendered unit, and systemctl commands without changes
packaging/linux/install-daemon.sh --dry-run

# Customize port or binary path
packaging/linux/install-daemon.sh --port 47892 --bin ~/.local/bin/grammarcraft-cli

# Inspect systemd status and authenticated GET /v1/health response
packaging/linux/install-daemon.sh --status

# Rotate the 32-byte hex Bearer token and restart the daemon
packaging/linux/install-daemon.sh --rotate-token

# Stop, disable, and remove the unit (keeps ~/.config/grammarcraft/api-token unless --purge-token is passed)
packaging/linux/install-daemon.sh --uninstall
```

- **Auth & hardening:** generates a 32-byte random hex Bearer token in `~/.config/grammarcraft/api-token` (`chmod 600` inside a `chmod 700` directory) and configures `NoNewPrivileges=true` + `UMask=0077` (avoiding unprivileged user-namespace failures on Snap/Ubuntu).
- **ONNX auto-discovery:** `grammarcraft-cli api` automatically loads ONNX specialist bundles installed under `~/.local/share/grammarcraft/models/active-{pt-br,en-us}`.
- **Browser extension pairing:** open the Firefox/Chromium GrammarCraft extension popup, set the Local Daemon URL to `http://127.0.0.1:47891` (or your chosen `--port`), and paste the token from `cat ~/.config/grammarcraft/api-token` (or pass `--show-token` during install).

App icons (12 assets under `../assets/app-icon/`) are derived from the original `../assets/app-icon/grammarcraft.svg` and recorded in `../ATTRIBUTION.md`.
