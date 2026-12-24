#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

DO_PGO=false
USE_CONTAINER=false
SET_MIME=false
WORKLOAD=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --pgo)
      DO_PGO=true
      shift
      if [[ $# -gt 0 && (-d "$1" || -f "$1") ]]; then
        WORKLOAD="$1"
        shift
      fi
      ;;
    --no-pgo)
      DO_PGO=false
      shift
      ;;
    --container)
      USE_CONTAINER=true
      shift
      ;;
    --native)
      USE_CONTAINER=false
      shift
      ;;
    --rebuild)
      # Kept for compatibility. Cargo now checks freshness on every install.
      shift
      ;;
    --set-default)
      SET_MIME=true
      shift
      ;;
    --no-mime)
      SET_MIME=false
      shift
      ;;
    -h|--help)
      echo "Usage: ./install.sh [OPTIONS] [VIDEO_OR_DIR]"
      echo ""
      echo "Industrial-grade standalone installer for Video Player (GTK 4 / Libadwaita / Wayland)."
      echo "Defaults to fast native Zen 3 + Fat LTO compilation without containers."
      echo ""
      echo "Options:"
      echo "  --pgo [PATH] Run two-pass PGO build using --test-stress + brief 2s video samples"
      echo "  --container  Build inside isolated Fedora container instead of host"
      echo "  --rebuild    Check for changes and rebuild (default)"
      echo "  --set-default Use Videos for the media types in its desktop entry (opt in)"
      echo "  --no-mime    Skip registering Video Player as default handler for video formats"
      echo "  -h, --help   Show this help message and exit"
      exit 0
      ;;
    *)
      if [[ -d "$1" || -f "$1" ]]; then
        WORKLOAD="$1"
        DO_PGO=true
        shift
      else
        echo "Unknown option: $1" >&2
        echo "Run './install.sh --help' for usage." >&2
        exit 1
      fi
      ;;
  esac
done

# Step 1: Ensure optimized release binary is built
BUILD_ARGS=()
if [[ "${DO_PGO}" == "true" ]]; then
  BUILD_ARGS+=("--pgo")
  if [[ -n "${WORKLOAD}" ]]; then
    BUILD_ARGS+=("${WORKLOAD}")
  fi
fi
if [[ "${USE_CONTAINER}" == "true" ]]; then
  BUILD_ARGS+=("--container")
fi

# Let Cargo check freshness even if a previous release is present.
"${ROOT_DIR}/build.sh" "${BUILD_ARGS[@]}"

# Step 2: Install standalone binary, icon, and validated desktop integration
"${ROOT_DIR}/install-desktop.sh"

# File associations are a separate, explicit choice.
if [[ "${SET_MIME}" == "true" ]]; then
  command -v xdg-mime >/dev/null || { echo "xdg-mime is required for --set-default" >&2; exit 1; }
  IFS=';' read -ra MIME_TYPES <<< "$(sed -n 's/^MimeType=//p' "${ROOT_DIR}/assets/io.github.videoplayer.App.desktop")"
  for mime in "${MIME_TYPES[@]}"; do
    xdg-mime default io.github.videoplayer.App.desktop "${mime}"
  done
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${XDG_DATA_HOME:-$HOME/.local/share}/applications" 2>/dev/null || true
  fi
fi

INSTALLED_BIN="${PREFIX:-$HOME/.local}/bin/video-player"
VERSION_CHECK=$("${INSTALLED_BIN}" --version)
echo "[video-player] Verified ${VERSION_CHECK}"

if [[ ":${PATH}:" != *":${PREFIX:-$HOME/.local}/bin:"* ]]; then
  echo "[video-player] To launch from the terminal, add '${PREFIX:-$HOME/.local}/bin' to PATH."
fi

echo "[video-player] Done! Launch 'Videos' from GNOME or choose it in Open With."
