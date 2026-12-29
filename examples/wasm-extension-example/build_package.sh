#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
package_dir="$root/examples/wasm-extension-example/package"
cd "$root"
cargo build -p wasm-extension-example --target wasm32-unknown-unknown --release
cp "$root/target/wasm32-unknown-unknown/release/wasm_extension_example.wasm" "$package_dir/extension.wasm"
echo "package ready: $package_dir"
ls -lh "$package_dir"
