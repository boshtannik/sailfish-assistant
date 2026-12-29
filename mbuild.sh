#!/bin/sh
# Build sailfish-assistant (headless CLI/RPM) via mb2 in the sailo-rs Docker image.
#
# Usage:
#   ./mbuild.sh              # release aarch64 (default)
#   ./mbuild.sh --debug      # debug aarch64
#
# The build cache lives in ~/.cache/sailfish-assistant-sailfish/cache.
set -e

PROJ="$(cd "$(dirname "$0")" && pwd)"
CACHE="$HOME/.cache/sailfish-assistant-sailfish/cache"
OUT="$HOME/.cache/sailfish-assistant-sailfish/out"
IMAGE="registry.gitlab.com/whisperfish/sailo-rs/rust-aarch64-5.2.0.15:latest"
TARGET="SailfishOS-5.2.0.15-aarch64"

MODE=release
GEN_ICON=1
for arg in "$@"; do
    case "$arg" in
        --release) MODE=release ;;
        --debug) MODE=debug ;;
        --no-icon) GEN_ICON=0 ;;
        -h|--help)
            echo "Build sailfish-assistant RPM."
            echo "  ./mbuild.sh          — release aarch64"
            echo "  ./mbuild.sh --debug  — debug aarch64"
            echo "  ./mbuild.sh --no-icon — keep current launcher icon"
            exit 0 ;;
        *)
            echo "unknown flag: $arg" >&2
            exit 1 ;;
    esac
done

command -v docker >/dev/null 2>&1 || {
    echo "docker not found: the RPM is built in the sailo-rs image." >&2
    exit 1
}

# Fresh launcher icon for every build: standard Sailfish leaf shape,
# random gradient per build, AI spark glyph. Disable with --no-icon.
if [ "$GEN_ICON" = 1 ]; then
    command -v python3 >/dev/null 2>&1 || { echo "python3 not found (needed for icon generator; use --no-icon to skip)" >&2; exit 1; }
    python3 "$PROJ/tools/gen-icon.py" --final
fi

mkdir -p "$CACHE" "$OUT"
chmod 777 "$CACHE" "$OUT" 2>/dev/null || true
rm -f "$OUT"/*.rpm

SPEC="$PROJ/rpm/sailfish-assistant.spec"
REL="$(sed -n 's/^Release:[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$SPEC")"
NEW_REL=$((REL + 1))
sed -i "s/^Release:.*/Release:    $NEW_REL/" "$SPEC"
awk -v rel="$NEW_REL" '
  !done && /^\* .* - [0-9]+\.[0-9]+\.[0-9]+-[0-9]+$/ {
    sub(/-[0-9]+$/, "-" rel)
    done = 1
  }
  { print }
' "$SPEC" > "$SPEC.tmp" && mv "$SPEC.tmp" "$SPEC"
echo "release: $REL -> $NEW_REL"

docker run --rm \
  -e MBUILD_MODE="$MODE" \
  -e CARGO_HOME=/home/mersdk/cargo-cache/cargo-home \
  -e CARGO_NET_RETRY=10 \
  -e CARGO_HTTP_TIMEOUT=300 \
  -e CARGO_HTTP_LOW_SPEED_LIMIT=0 \
  -v "$PROJ:/src:ro" \
  -v "$OUT:/out" \
  -v "$CACHE:/home/mersdk/cargo-cache" \
  "$IMAGE" bash -lc '
  set -e
  echo "MBUILD_MODE=$MBUILD_MODE target='"$TARGET"'"
  rm -rf ~/sailfish-assistant-build
  mkdir -p ~/sailfish-assistant-build
  cd /src
  tar -cf - \
    --exclude=./.git \
    --exclude=./target \
    --exclude=./gui/target \
    --exclude=./examples/native-example-plugin/package/bin \
    --exclude=./sailfish-assistant-*.rpm \
    . | tar -xf - -C ~/sailfish-assistant-build
  cd ~/sailfish-assistant-build
  # whisper.cpp (STT) source cache + FUTO --audio-ctx patch.
  WHISPER_DIR="$HOME/cargo-cache/whisper.cpp-aarch64"
  if [ ! -d "$WHISPER_DIR" ]; then
    rm -rf /tmp/whisper-sa
    mkdir -p /tmp/whisper-sa
    curl -fsSL -o /tmp/whisper-sa.tar.gz \
      "https://github.com/ggml-org/whisper.cpp/archive/refs/tags/v1.5.4.tar.gz"
    tar -xzf /tmp/whisper-sa.tar.gz -C /tmp/whisper-sa
    rm -rf "$WHISPER_DIR"
    mv /tmp/whisper-sa/whisper.cpp-1.5.4 "$WHISPER_DIR"
    rm -rf /tmp/whisper-sa /tmp/whisper-sa.tar.gz
  fi
  mkdir -p third_party
  ln -sfn "$WHISPER_DIR" third_party/whisper.cpp
  if ! grep -qF -- "--audio-ctx" third_party/whisper.cpp/examples/main/main.cpp; then
    patch -p1 -d third_party/whisper.cpp < /src/packaging/whisper-cli-audio-ctx.patch
  fi
  if ! grep -qF -- "audio_ctx_before_detect" third_party/whisper.cpp/whisper.cpp; then
    patch -p1 -d third_party/whisper.cpp < /src/packaging/whisper-audio-ctx-before-detect.patch
  fi
  if ! grep -qF -- "reuse_detect_encoding" third_party/whisper.cpp/whisper.cpp; then
    patch -p1 -d third_party/whisper.cpp < /src/packaging/whisper-reuse-detect-encoding.patch
  fi
  # Piper (TTS): prebuilt static aarch64 release.
  PIPER_DIR="$HOME/cargo-cache/piper-aarch64"
  if [ ! -e "$PIPER_DIR/piper/piper" ]; then
    curl -fsSL -o /tmp/piper-aarch64.tar.gz \
      "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_linux_aarch64.tar.gz"
    rm -rf "$PIPER_DIR"
    mkdir -p "$PIPER_DIR"
    tar -xzf /tmp/piper-aarch64.tar.gz -C "$PIPER_DIR"
    rm -f /tmp/piper-aarch64.tar.gz
  fi
  test -x "$PIPER_DIR/piper/piper"
  mb2 -n -t '"$TARGET"' --no-snapshot=force build
  echo "=== RPM ($MBUILD_MODE) ==="
  ls -l RPMS/*.rpm
  cp -v RPMS/*.rpm /out/
'

cp -v "$OUT"/*.rpm "$PROJ"
