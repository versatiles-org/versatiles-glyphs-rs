#!/usr/bin/env bash
cd "$(dirname "$0")/.."

echo "cargo fmt"
result=$(CARGO_TERM_COLOR=always cargo fmt --all -- --check 2>&1)
if [ "$result" != "" ]; then
	echo -e "$result\nERROR DURING: cargo fmt"
	exit 1
fi

echo "cargo check"
result=$(CARGO_TERM_COLOR=always cargo check --workspace --all-features --all-targets 2>&1)
if [ $? -ne 0 ]; then
	echo -e "$result\nERROR DURING: cargo check"
	exit 1
fi

echo "cargo clippy without the cli feature"
result=$(CARGO_TERM_COLOR=always cargo clippy --lib --tests --no-default-features -- -D warnings 2>&1)
if [ $? -ne 0 ]; then
	echo -e "$result\nERROR DURING: cargo clippy --no-default-features"
	exit 1
fi

# The WebAssembly package. Its Node test (`npm test` in versatiles_glyphs_wasm/) also needs
# wasm-bindgen-cli, so only CI runs it.
echo "cargo clippy of the WebAssembly package"
result=$(CARGO_TERM_COLOR=always cargo clippy -p versatiles_glyphs_wasm --target wasm32-unknown-unknown -- -W missing_docs -D warnings 2>&1)
if [ $? -ne 0 ]; then
	echo -e "$result\nERROR DURING: cargo clippy -p versatiles_glyphs_wasm"
	exit 1
fi

echo "cargo clippy"
result=$(CARGO_TERM_COLOR=always cargo clippy --all-features --all-targets -- -W missing_docs -D warnings 2>&1)
if [ $? -ne 0 ]; then
	echo -e "$result\nERROR DURING: cargo clippy:\n$1"
	exit 1
fi

echo "cargo test"
result=$(CARGO_TERM_COLOR=always cargo test --all-features --all-targets 2>&1)
if [ $? -ne 0 ]; then
	echo -e "$result\nERROR DURING: cargo test:\n$1"
	exit 1
fi

echo "cargo test doc"
result=$(CARGO_TERM_COLOR=always cargo test --doc 2>&1)
if [ $? -ne 0 ]; then
	echo -e "$result\nERROR DURING: cargo test --doc:\n$1"
	exit 1
fi
