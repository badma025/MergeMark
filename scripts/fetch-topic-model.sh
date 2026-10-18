#!/usr/bin/env bash
# Puts MergeMark's topic model in src-tauri/topic-model, beside its committed
# topic-model.json, where the build bundles it (tauri.windows.conf.json,
# tauri.macos.conf.json) and `tauri dev` and the tests find it.
#   bash scripts/fetch-topic-model.sh
# The model is all-MiniLM-L6-v2 (sentence-transformers, Apache 2.0; the
# licence is in src-tauri/licenses) at a pinned revision, each file checked
# against its SHA-256. Its matrices are then stored in 8 bits a row by the
# app's own code (examples/topic_model_8bit.rs), which always gives the same
# file, checked too, and the full-precision weights are deleted. Nothing it
# fetches is committed: the repository is public, and the weights are large.
# It compiles the app, so the frontend must be built first (npm run build).
set -euo pipefail
repo=sentence-transformers/all-MiniLM-L6-v2
revision=1110a243fdf4706b3f48f1d95db1a4f5529b4d41
root="$(cd "$(dirname "$0")/.." && pwd)"
dir="$root/src-tauri/topic-model"

sha256() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
has() { [ -f "$dir/$1" ] && [ "$(sha256 "$dir/$1")" = "$2" ]; }
check() {
  local got
  got="$(sha256 "$1")"
  [ "$got" = "$2" ] || { echo "$(basename "$1") is not the file this script expects (SHA-256 $got)" >&2; exit 1; }
}
fetch() {
  has "$1" "$2" && return
  echo "downloading $repo $1"
  curl -fsSL --retry 3 "https://huggingface.co/$repo/resolve/$revision/$1" -o "$dir/$1.part"
  check "$dir/$1.part" "$2"
  mv "$dir/$1.part" "$dir/$1"
}

fetch config.json 953f9c0d463486b10a6871cc2fd59f223b2c70184f49815e7efbcab5d8908b41
fetch tokenizer.json be50c3628f2bf5bb5e3a7f17b1f74611b2561a3a27eeab05e5aa30f411572037
q8=d24704636989f9c0287fea4c16b4db6323edc406d41c1649b5f5b3637baf075d
if ! has model.q8.safetensors "$q8"; then
  fetch model.safetensors 53aa51172d142c89d9012cce15ae4d6cc0ca6895895114379cacb4fab128d9db
  echo "storing the weights in 8 bits"
  # The app's build checks that every file it bundles exists, this one too:
  # an empty stand-in lets the converter build, and goes if anything fails.
  trap 'has model.q8.safetensors "$q8" || rm -f "$dir/model.q8.safetensors" "$dir/model.q8.safetensors.part"' EXIT
  : > "$dir/model.q8.safetensors"
  cargo run --quiet --manifest-path "$root/src-tauri/Cargo.toml" --example topic_model_8bit -- "$dir/model.safetensors" "$dir/model.q8.safetensors.part"
  check "$dir/model.q8.safetensors.part" "$q8"
  mv "$dir/model.q8.safetensors.part" "$dir/model.q8.safetensors"
fi
rm -f "$dir/model.safetensors"
echo "topic model in $dir: $(du -sh "$dir" | cut -f1)"
