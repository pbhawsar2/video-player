# AGENTS.md — Video Player

## 1. Authority & Freedom
- **Improve freely within scope:** refactor, split large files, fix root causes, optimize decode/power/idle/UI, remove dead code, add tests, and update docs without asking first—provided invariants and verification pass.
- **Ask first before:** `git commit`, `git push`, tags, history/remote/branch edits, discarding uncommitted changes, or deleting user config.

## 2. Git & Security
- Never run `git commit`/`git push`/`git reset --hard`/`git clean -fd`/`git restore` without explicit user approval.
- Zero credentials, tokens, PII, or hardcoded personal paths (`/home/<user>`) in tracked files.
- Keep `target/`, `*.profraw`, and `.cache` gitignored.

## 3. Architecture & Key Files
- Strict 3-layer split (matching `Photos`): `src/core/` (pure, zero GTK/GSt/OS) | `src/hw/` (DRM/RTD3/VA-API/GSt ranks/sysfs) | `src/ui/` (GTK 4.24 / Libadwaita / `0 Hz` idle loop).
- Key files: `Cargo.toml`, `.cargo/config.toml`, `src/main.rs`, `src/lib.rs`, `src/pipeline.rs`, `src/config.rs`, `src/hw/{policy,telemetry}.rs`, `src/ui/{mod,theme,win_controls}.rs`.

## 4. Stability & Safety Invariants
- Keep NVIDIA dGPU RTD3 `suspended` (`~0 W`) by default on `eDP-1` (`--allow-nvidia` opt-in); maintain per-route GStreamer registries (`igpu`/`dual`).
- Preserve zero-copy `DMA-BUF` (`vah264dec`/`vavp9dec`/`vah265dec` → `gtk4paintablesink` → `GtkGraphicsOffload`), throttled `dav1ddec`, `1 MiB` `filesrc` blocks, `media.role=Movie`, and `0 Hz` idle timer stop when overlays hide.
- Keep Zen 3 / LTO baseline: `.cargo/config.toml` `-C target-cpu=znver3`, `Cargo.toml` `lto="fat"`, `codegen-units=1`, `strip="symbols"`, `panic="abort"`.
- Install scripts: native container-free default, standalone binaries via `install -p -m 755` (no fragile symlinks).

## 5. Build, Test & Verify
```bash
cargo check --all-targets
cargo test --release
./build.sh
./target/release/video-player --probe
./target/release/video-player --test-stress
```
- Optional PGO: `./build.sh --pgo [VIDEO_OR_DIR]` / `./install.sh --pgo [VIDEO_OR_DIR]`.
- When touching scripts/desktop files: `bash -n *.sh`, `desktop-file-validate`.

## 6. Style & Completion
- Rust Edition 2024; clean warnings and errors.
- Report concise summary with `file://` links and exact verification output; show diff summary + proposed Conventional Commit message when requesting commit/push approval.
- Keep docs strictly to `README.md` and `AGENTS.md`.
