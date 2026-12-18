# @versatiles/glyphs

Renders SDF glyphs for MapLibre from font files, in the browser and in Node. It is the
[versatiles_glyphs](../README.md) renderer compiled to WebAssembly, and produces the same bytes as
the CLI.

```bash
npm install @versatiles/glyphs
```

## Usage

```js
import init, { Font } from '@versatiles/glyphs';

// In the browser, init() fetches the module next to the script.
await init();

// In Node, pass the module's bytes, which the package exports as "@versatiles/glyphs/wasm":
//   const path = fileURLToPath(import.meta.resolve('@versatiles/glyphs/wasm'));
//   await init({ module_or_path: readFileSync(path) });

// Earlier files win, like the `merge` command of the CLI.
const font = Font.load([regularBytes, arabicBytes, cjkBytes]);

font.name;                                 // "Noto Sans Regular", from the first file
font.ranges();                             // Uint32Array of the range starts that have glyphs
font.renderRange(1536);                    // Uint8Array: the file 1536-1791.pbf
font.renderRange(1536, { sdfStep: 4 });    // like --sdf-step 4
font.free();                               // release the memory of the font
```

A call renders one range, so a tool renders only what it needs, e.g. behind MapLibre's `addProtocol`.
A range without glyphs gives a valid, empty range, as the CLI writes it. The module is single-threaded:
to render several ranges at once, load it in several Web Workers.

## Building

Needs the Rust target `wasm32-unknown-unknown` and `wasm-bindgen-cli` in exactly the version of the
`wasm-bindgen` crate in [Cargo.toml](Cargo.toml):

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
```

Then, in this directory:

```bash
npm run build   # writes pkg/
npm test        # compares every range with the CLI, run with `cargo run`
```

The crate is a workspace member, but not a default member, so `cargo build` and `cargo test` in the
repository root don't build it. It is built with the `wasm` profile: like `release`, but unstripped,
because wasm-bindgen needs a section that stripping removes.

## Releasing

The package is published with every release of versatiles_glyphs, with the same version, by
[release.yml](../.github/workflows/release.yml). The versions in `package.json` and `Cargo.toml` are
placeholders. npm trusts that workflow through trusted publishing, so no npm token is stored.
