#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
package_dir="$root/examples/wasm-extension-example/package"
cd "$root"
cargo build -p wasm-extension-example --target wasm32-unknown-unknown --release
cp "$root/target/wasm32-unknown-unknown/release/wasm_extension_example.wasm" "$package_dir/extension.wasm"
(cd "$package_dir" && rm -f ../hello-example.zip && zip -qr ../hello-example.zip extension.toml commands.en.toml extension.wasm)
echo "package ready: $package_dir (archive: examples/wasm-extension-example/hello-example.zip)"
ls -lh "$package_dir"
