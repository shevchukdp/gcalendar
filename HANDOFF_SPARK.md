# HANDOFF_SPARK.md — DGX Spark Bootstrap Instructions

> **TEMPORARY FILE FOR HANDOFF** — Delete after successful bootstrap on DGX Spark.

---

## 1. Prerequisites on DGX Spark (Linux ARM64)

```bash
# System packages (Ubuntu/Debian base)
sudo apt update && sudo apt install -y \
    build-essential \
    pkg-config \
    libssl-dev \
    libwebkit2gtk-4.1-dev \
    libgtk-3-dev \
    libayatana-appindicator3-dev \
    librsvg2-dev \
    clang \
    lld \
    llvm \
    curl \
    git

# Rust toolchain
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
rustup default stable
rustup target add x86_64-pc-windows-msvc   # Windows cross-compile
rustup target add x86_64-unknown-linux-gnu # Native Linux
rustup target add aarch64-unknown-linux-gnu # Native ARM64 Linux

# Cross-compilation tool (Microsoft's xwin)
cargo install cargo-xwin

# Optional: osxcross for macOS targets (complex, skip if not needed)
# See https://github.com/tpoechtrager/osxcross
```

---

## 2. Clone & Configure Repository

```bash
# Clone
git clone https://github.com/shevchukdp/gcalendar.git
cd gcalendar

# Verify line endings (should be LF)
git config core.autocrlf false
git config core.eol lf

# Check submodules (if any)
git submodule update --init --recursive
```

---

## 3. Configure Secrets (DO NOT COMMIT)

Create local config files (gitignored):

```bash
# OpenCode config — copy from Windows %USERPROFILE%\.config\opencode\opencode.json
# but REPLACE any API keys / PATs with DGX-specific values
mkdir -p ~/.config/opencode
# Edit ~/.config/opencode/opencode.json with your DGX model endpoints

# GitHub PAT for pushing (create new PAT on GitHub with repo scope)
# Store in env var or git credential helper:
git config --global credential.helper store
# Then on first push, enter PAT when prompted

# Or use SSH (recommended):
# 1. Generate key: ssh-keygen -t ed25519 -C "dgx-spark"
# 2. Add ~/.ssh/id_ed25519.pub to GitHub Settings → SSH Keys
# 3. git remote set-url origin git@github.com:shevchukdp/gcalendar.git
```

---

## 4. Verify Build (Native Linux First)

```bash
# Native Linux build (verifies no regression)
cargo build --release --workspace --locked

# Run tests
cargo test --workspace --locked

# Check eframe app
./target/release/gcalendar --help
```

---

## 5. Cross-Compile for Windows x64 (Primary Deliverable)

```bash
# Build eframe app for Windows (primary shipped binary)
cargo xwin build --release --target x86_64-pc-windows-msvc -p gcalendar --locked

# Output: target/x86_64-pc-windows-msvc/release/gcalendar.exe

# Build Tauri shell for Windows (optional, for tray/popover)
cargo xwin build --release --target x86_64-pc-windows-msvc -p gcalendar-shell --manifest-path src-tauri/Cargo.toml --locked

# Output: target/x86_64-pc-windows-msvc/release/gcalendar-shell.exe
```

### Expected Cargo.toml Adjustments for Cross-Compile

The root `Cargo.toml` has `eframe` with `x11`/`wayland` features. For Windows target, these must be disabled. Options:

**Option A: Target-specific features (recommended)**
```toml
# In root Cargo.toml, add:
[target.'cfg(not(target_os = "windows"))'.dependencies]
eframe = { version = "0.38", default-features = false, features = ["default_fonts", "glow", "x11", "wayland"] }

[target.'cfg(target_os = "windows")'.dependencies]
eframe = { version = "0.38", default-features = false, features = ["default_fonts", "glow"] }
```

**Option B: Build with `--no-default-features` + manual features**
```bash
cargo xwin build --release --target x86_64-pc-windows-msvc -p gcalendar --no-default-features --features "eframe/default_fonts,eframe/glow"
```

---

## 6. Verify Windows Binary (on DGX via Wine or copy to Windows)

```bash
# Quick smoke test with Wine (if installed)
sudo apt install -y wine64
wine64 target/x86_64-pc-windows-msvc/release/gcalendar.exe --version

# Or copy to Windows machine and run:
# gcalendar.exe --help
```

---

## 7. Ready-to-Paste OpenCode Prompt

Copy this entire block and paste into OpenCode on DGX Spark after cloning:

```
I'm continuing gcalendar development on DGX Spark (Linux ARM64). 
The project is at C:/_AI/CraftAny/gCal/app on Windows, now at ~/gcalendar on DGX.

Key context:
- Cross-compiling to Windows x64 via cargo-xwin (primary target)
- Native Linux/macOS builds also needed
- Current version: 0.2.0 in development (0.1.2 released)
- All workspace tests pass (600+ tests)
- Architecture: eframe/egui 0.38 + Tauri 2, SQLite (rusqlite bundled), 7 crates
- C deps: SQLite (bundled, compiles via cargo-xwin), keyring, tauri (WinRT on Windows)

Read AGENTS.md and TASKS.md for full context.

Immediate tasks:
1. Verify cargo build --release --workspace --locked works natively
2. Fix eframe features for Windows cross-compile (disable x11/wayland)
3. Run cargo xwin build --release --target x86_64-pc-windows-msvc -p gcalendar
4. Continue in-progress design-copy items (D5, D9, D11, D13, D15, D16, D25, D27, D32, D33, D34)

Model roster available: local fleetml (Qwen), spark02 (DeepSeek), NVIDIA endpoints (ultra/glm/qwen4/minimax/deepseek-free). Stagger to avoid 429.
```

---

## 8. Token Migration Checklist

| Secret | Windows Location | DGX Action |
|--------|------------------|------------|
| GitHub PAT | `%USERPROFILE%\.config\opencode\opencode.json` (or env) | Create new PAT on GitHub → add to DGX `~/.config/opencode/opencode.json` or `git credential` |
| OpenCode model API keys | `%USERPROFILE%\.config\opencode\opencode.json` | Copy provider configs, update base URLs if needed |
| SSH key | `%USERPROFILE%\.ssh\id_ed25519` | Generate new on DGX (`ssh-keygen -t ed25519`), add to GitHub |
| Tauri signing cert | `%USERPROFILE%\.tauri\` | Re-create or copy if needed for releases |

**⚠️ NEVER commit tokens to repo.** All secret files are in `.gitignore`.

---

## 9. Useful Commands Reference

```bash
# Clean everything
cargo clean
rm -rf target/ src-tauri/target/ node_modules/

# Full test suite
cargo test --workspace --locked

# Cross-compile Windows (eframe app)
cargo xwin build --release --target x86_64-pc-windows-msvc -p gcalendar --locked

# Cross-compile Windows (Tauri shell)
cargo xwin build --release --target x86_64-pc-windows-msvc -p gcalendar-shell --manifest-path src-tauri/Cargo.toml --locked

# Native Linux release
cargo build --release --workspace --locked

# Format check
cargo fmt --all -- --check

# Clippy
cargo clippy --workspace --locked -- -D warnings
```

---

## 10. Known Issues to Watch

1. **eframe x11/wayland features** — Must be disabled for Windows target (see Option A above)
2. **Disk space** — Windows host had ENOSPC issues; DGX should have ample space
3. **429 rate limits** — Stagger subagent dispatches (max 2 concurrent per model)
4. **Tauri Windows build** — Requires full Windows SDK via `cargo-xwin` (auto-downloads ~2GB on first run)
5. **Line endings** — `.gitattributes` enforces LF; verify with `git config core.eol lf`

---

*Delete this file after successful bootstrap.*