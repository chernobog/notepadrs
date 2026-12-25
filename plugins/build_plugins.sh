#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST_DIR="$ROOT_DIR/plugins/dist"
mkdir -p "$DIST_DIR"

build_plugin() {
  local dir="$1"
  local crate_name="$2"
  local out_dir="$DIST_DIR/$dir"

  echo "Building WASM plugin: $dir ($crate_name)"
  cargo build \
    --manifest-path "$ROOT_DIR/plugins/$dir/Cargo.toml" \
    --target wasm32-unknown-unknown \
    --release

  mkdir -p "$out_dir"
  cp "$ROOT_DIR/plugins/$dir/plugin.toml" "$out_dir/plugin.toml"
  cp "$ROOT_DIR/plugins/$dir/target/wasm32-unknown-unknown/release/${crate_name}.wasm" "$out_dir/plugin.wasm"
  echo "  -> $out_dir/plugin.wasm ($(wc -c < "$out_dir/plugin.wasm") bytes)"
}

build_plugin "text-tools" "notepadrs_text_tools"
build_plugin "json-base64-tools" "notepadrs_json_base64_tools"
build_plugin "hash-uuid-tools" "notepadrs_hash_uuid_tools"
build_plugin "markdown-csv-tools" "notepadrs_markdown_csv_tools"

echo ""
echo "Done! Sign plugins before distributing with:"
echo "  cargo run --bin notepadrs-plugin-sign -- keygen my-plugin.key"
echo "  cargo run --bin notepadrs-plugin-sign -- sign plugins/dist/text-tools my-plugin.key"
echo "  cargo run --bin notepadrs-plugin-sign -- sign plugins/dist/json-base64-tools my-plugin.key"
echo "  cargo run --bin notepadrs-plugin-sign -- sign plugins/dist/hash-uuid-tools my-plugin.key"
echo "  cargo run --bin notepadrs-plugin-sign -- sign plugins/dist/markdown-csv-tools my-plugin.key"
