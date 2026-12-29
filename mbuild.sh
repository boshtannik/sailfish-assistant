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
for arg in "$@"; do
    case "$arg" in
        --release) MODE=release ;;
        --debug) MODE=debug ;;
        -h|--help)
            echo "Build sailfish-assistant RPM."
            echo "  ./mbuild.sh          — release aarch64"
            echo "  ./mbuild.sh --debug  — debug aarch64"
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

mkdir -p "$CACHE" "$OUT"
chmod 777 "$CACHE" "$OUT" 2>/dev/null || true
rm -f "$OUT"/*.rpm

SPEC="$PROJ/rpm/sailfish-assistant.spec"
REL="$(sed -n 's/^Release:[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$SPEC")"
sed -i "s/^Release:.*/Release:    $((REL + 1))/" "$SPEC"
echo "release: $REL -> $((REL + 1))"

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
    --exclude=./examples/native-example-plugin/package/bin \
    . | tar -xf - -C ~/sailfish-assistant-build
  cd ~/sailfish-assistant-build
  mb2 -n -t '"$TARGET"' --no-snapshot=force build
  echo "=== RPM ($MBUILD_MODE) ==="
  ls -l RPMS/*.rpm
  cp -v RPMS/*.rpm /out/
'

cp -v "$OUT"/*.rpm "$PROJ"
