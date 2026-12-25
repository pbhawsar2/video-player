# Videos

Ultra-low-power, bezel-less native Linux video player in **Rust (Edition 2024) + GTK 4.24 + Libadwaita 1.10 + GStreamer 1.28**, tuned for Fedora/GNOME Wayland hybrid **AMD iGPU (`VCN` + `DMA-BUF`) + NVIDIA dGPU (`RTD3 suspended`)** laptops. Companion 3-layer architecture to `Photos`.

## Desktop appearance

Open the sun button in the title bar to choose **System**, **Light** or **Dark**. System follows GNOME. The app saves your choice separately from UI zoom. Use `--scale 1.2` to launch at 120% scale.

## Architecture

| Layer | Path | Role |
| :--- | :--- | :--- |
| Core | `src/core/playback.rs` | Pure, toolkit/HW-agnostic: time formatting, speed presets/snapping, UI scale clamping |
| Hardware | `src/hw/` | `policy.rs` (DRM connector topology, RTD3 isolation, per-route GSt registry, codec ranks), `telemetry.rs` (dynamic PCI RTD3, `BAT*`/APU watts, fan RPM, RSS, CPU% 16T, I/O) |
| UI | `src/ui/` | `mod.rs` (session, `0 Hz` event-driven idle loop, auto-hiding controls, aspect auto-fit, gestures, QA suite), `theme.rs` (light and dark CSS + `spx()`), `win_controls.rs` (Cairo window buttons) |
| Media / Config | `src/pipeline.rs`, `src/config.rs`, `src/lib.rs`, `src/main.rs` | Event-driven GStreamer actor (`NV12`/`P010` `DMA-BUF` → `gtk4paintablesink` → `GtkGraphicsOffload`, `1 MiB` `filesrc` blocks, `dav1ddec` throttle, `pipewiresink` `media.role=Movie`), `~/.config/video-player/config.json`, CLI |

Key optimizations: zero-copy VCN decode (H.264/VP9/HEVC 8/10-bit) + Wayland Direct Scanout, per-route GSt registries (`gstreamer-registry-{igpu,dual}.bin`), throttled SW AV1 (`n-threads=4` battery / `6` AC, `max-frame-delay=2`), `0 Hz` idle wakeups once overlays hide, Zen 3 + Fat LTO (`~1.2 MiB` standalone binary).

## Prerequisites

- **Fedora**: `sudo dnf install rust cargo pkgconf-pkg-config gtk4-devel libadwaita-devel gstreamer1-devel`
- **Ubuntu/Debian**: `sudo apt install cargo rustc pkg-config libgtk-4-dev libadwaita-1-dev libgstreamer1.0-dev`
- **Arch**: `sudo pacman -S rust cargo pkgconf gtk4 libadwaita gstreamer`

Playback also requires the GStreamer GTK 4 paintable sink, demuxers, and decoders for your formats. Check `gst-inspect-1.0 gtk4paintablesink` when troubleshooting startup. Hardware acceleration depends on the installed drivers and plugins. Videos prefers the optional FDK AAC decoder for faster first playback when no custom AAC decoder ranks are provided in `GST_PLUGIN_FEATURE_RANK`. Other installed AAC decoders remain available.

## Build, Install & Uninstall

The installer adds a launcher and advertises supported types in **Open With**. Changing current file associations requires an explicit `--set-default`. A custom `PREFIX` must be on the desktop's data search path for its launcher to appear.

```bash
./install.sh                    # Native Zen 3 + Fat LTO -> ~/.local/bin/video-player
./install.sh --pgo [PATH]       # Two-pass PGO (--test-stress + 2s local samples)
./install.sh --rebuild          # Check for source changes (already the default)
./install.sh --container        # Podman fallback (or ./build-container.sh / ./install-container.sh)
./install.sh --set-default      # Also select this app for the listed MIME types
./install.sh --no-mime          # Keep current defaults (compatibility flag)
PREFIX=/usr/local ./install.sh  # System-wide install
./install-desktop.sh            # Refresh binary/icon/desktop entry only
./uninstall.sh [--purge]        # Remove app (--purge also deletes config & GSt registry cache)
```

## CLI Flags & Shortcuts

```text
video-player [OPTIONS] [FILE_OR_URI]...
  --probe                  Print hardware isolation, GPU connectors & GStreamer codec ranks
  --hud                    Start with telemetry HUD visible
  --allow-nvidia           Allow NVIDIA NVDEC (disabled by default on eDP-1 for RTD3 ~0W)
  --speed <RATE>           Initial speed preset (0.5, 0.75, 1, 1.25, 1.5, 2)
  --scale <FACTOR>         UI scale (0.85..2.00, default 1.20)
  --auto-quit-secs <N>     Play N seconds, print telemetry, exit
  --test-stress            Run automated VP9/H.264/HEVC, speed (1x..2x) & seek QA suite
```

Shortcuts: `Space/K` play/pause | `Single-Tap` HUD toggle | `Double-Tap/F/F11` fullscreen | `Esc` exit fullscreen | `Left/Right/Wheel(seek)` `±5s` | `J/L` `±10s` | `Home/0` start | `Up/Down` volume `±5%` | `M` mute | `[/]` speed (`0.5x to 2x`) | `I` telemetry | `Ctrl+O` open | `Ctrl+=/−/0` scale | `Ctrl+Q/W` quit.

## Playback queue

Open several videos together from Files, the file chooser, a drop, or the CLI. Videos replaces the current queue, plays in order, and skips unplayable entries when another item is available. Use **Page Up / Page Down** or the previous and next controls to change items. **R** toggles repeat for the current video. **1–9** seek to 10–90% on seekable media. HTTP and HTTPS streams require matching GStreamer plugins. Only local files enter Recents.

## Verification

Run `cargo check --all-targets`, `cargo test --release`, and `./build.sh`. In a graphical session with FFmpeg and libx264, run `cargo test --release --test queue_playback -- --ignored` to check damaged-file recovery, automatic advance, and frame delivery. Run `VIDEO_PLAYER_TEST_SILENT=1 target/release/video-player --test-stress` to check VP9, H.264, and HEVC with a synchronized silent audio sink. This checks decoding and rendering without testing physical audio output.
