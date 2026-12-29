#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
package_dir="$root/examples/wasm-example-plugin/package"
cd "$root"
cargo build -p example-plugin --target wasm32-unknown-unknown --release
cargo run -p example-plugin --bin emit_metadata -- "$package_dir/metadata.json"
cp "$root/target/wasm32-unknown-unknown/release/example_plugin.wasm" "$package_dir/example_plugin.wasm"
echo "package ready: $package_dir"
ls -lh "$package_dir"
