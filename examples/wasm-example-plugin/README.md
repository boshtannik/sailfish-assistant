# Example WASM plugin (`example`)

Reference Rust plugin compiled to `wasm32-unknown-unknown` using `assistant-wasm-sdk`.

Tools:

- `example_help` — generated help/docs from the plugin's Rust metadata
- `example_get` — reads a note via host capability `notes.get` (requires `notes.read`)
- `example_append` — appends to a note via host capability `notes.append` (requires `notes.write`)

## Layout

```text
wasm-example-plugin/
  Cargo.toml
  src/lib.rs                  # plugin handler + export_plugin!(handle_tool) + metadata()
  src/bin/emit_metadata.rs    # host-side metadata exporter
  build_package.sh            # builds wasm + writes package/metadata.json + copies artifact
  package/
    mcp.toml                  # package manifest (must match metadata.json manifest)
    metadata.json             # generated PackageMetadata (manifest + tool schemas/docs)
    example_plugin.wasm       # compiled architecture-independent plugin artifact
```

## Build the package

```bash
./examples/wasm-example-plugin/build_package.sh
```

This requires the `wasm32-unknown-unknown` Rust target.

## Validate the package

```bash
cargo run -p mcp-lint -- check examples/wasm-example-plugin/package
cargo run -p mcp-lint -- badge examples/wasm-example-plugin/package
cargo run -p mcp-lint -- docs examples/wasm-example-plugin/package --out target/example-docs.md
```
