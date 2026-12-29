#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
package_dir="$root/examples/native-example-plugin/package"
cd "$root"
cargo build -p native-example-plugin --release --bin native_example_plugin
cargo run -p native-example-plugin --bin emit_native_metadata -- "$package_dir/metadata.json"
mkdir -p "$package_dir/bin/x86_64"
cp "$root/target/release/native_example_plugin" "$package_dir/bin/x86_64/native_example_plugin"
chmod 755 "$package_dir/bin/x86_64/native_example_plugin"
echo "package ready: $package_dir"
ls -lh "$package_dir" "$package_dir/bin/x86_64"
