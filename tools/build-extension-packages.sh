#!/usr/bin/env bash
# Build the bundled Rust templates + WASM action modules into extension packages.
# Templates are authored in Rust (extensions/*/src/templates.rs, examples/...)
# with assistant-extension-sdk builders and embedded into each extension.wasm as
# the exported rules_json template. Run from anywhere.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

cargo build --release \
  -p extension-notes \
  -p extension-time \
  -p extension-timers \
  -p extension-alarms \
  -p wasm-extension-example \
  --target wasm32-unknown-unknown

cp target/wasm32-unknown-unknown/release/extension_notes.wasm extensions/notes/package/extension.wasm
cp target/wasm32-unknown-unknown/release/extension_time.wasm extensions/time/package/extension.wasm
cp target/wasm32-unknown-unknown/release/extension_timers.wasm extensions/timers/package/extension.wasm
cp target/wasm32-unknown-unknown/release/extension_alarms.wasm extensions/alarms/package/extension.wasm
cp target/wasm32-unknown-unknown/release/wasm_extension_example.wasm examples/wasm-extension-example/package/extension.wasm

(cd examples/wasm-extension-example/package && rm -f ../hello-example.zip && zip -qr ../hello-example.zip extension.toml extension.wasm)

echo "Extension packages built:"
ls -lh extensions/*/package/extension.{toml,wasm} examples/wasm-extension-example/package/extension.{toml,wasm} examples/wasm-extension-example/hello-example.zip
