[![Crates.io version](https://img.shields.io/crates/v/versatiles_glyphs?label=crates.io)](https://crates.io/crates/versatiles_glyphs)
[![Crates.io downloads](https://img.shields.io/crates/d/versatiles_glyphs?label=downloads)](https://crates.io/crates/versatiles_glyphs)
[![Code coverage](https://codecov.io/gh/versatiles-org/versatiles-glyphs-rs/branch/main/graph/badge.svg?token=2eUtj8ick2)](https://codecov.io/gh/versatiles-org/versatiles-glyphs-rs)
[![CI status](https://img.shields.io/github/actions/workflow/status/versatiles-org/versatiles-glyphs-rs/ci.yml)](https://github.com/versatiles-org/versatiles-glyphs-rs/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-Unlicense-green)](https://unlicense.org/)

# VersaTiles Glyphs

**VersaTiles Glyphs** is a Rust tool and library for generating signed distance field (SDF) glyphs from TrueType fonts. It aims for high-precision rendering by working directly with font vector outlines—no additional C++ libraries or wrappers required.

**See the results** for _Noto Sans_ (in several languages) here:  
[versatiles.org/versatiles-glyphs-rs](https://versatiles.org/versatiles-glyphs-rs/)

---

## Why Another Glyph Tool?

There are numerous glyph rendering projects — e.g., [font-maker](https://github.com/maplibre/font-maker), [fontnik](https://github.com/mapbox/fontnik), [node-fontnik](https://github.com/mapbox/node-fontnik), [sdf_font_tools](https://github.com/stadiamaps/sdf_font_tools), [sdf-glyph-foundry](https://github.com/mapbox/sdf-glyph-foundry), and [TinySDF](https://github.com/mapbox/tiny-sdf). However, many have tradeoffs such as low rendering precision, unmaintained code, or "unfavourable architecture".

VersaTiles Glyphs tries to:
- Render SDF with maximum accuracy.
- Render directly from the raw vector data - without intermediate rasterisation like TinySDF.
- Render Bezier curves with more than enough line segments.
- Compensates for rounding errors by shifting the glyphs by sub-pixel distances in the right direction, since the PBF values for `left`, `top` and `advance` must be integers.
- Fill in the Arabic presentation forms that MapLibre looks up (the forms of each letter and the lam-alef ligatures) when a font only reaches them through its GSUB table, so MapLibre draws joined Arabic with fonts like Lateef, Scheherazade New or Reem Kufi.
- Shrink the rare glyphs beyond the limits of MapLibre Native (e.g. the wide ligature ﷽ in bold fonts) just enough to fit, with a warning, because Native would drop them.
- Have no wrappers of external, unmaintained code.
- Have simple and straightforward build steps.
- Be actively maintained, any contributions are welcome.

## Installation

### 1. Via Installation Script

Use a single shell command to download and install the latest precompiled binary:

```bash
curl -Ls "https://github.com/versatiles-org/versatiles-glyphs-rs/raw/refs/heads/main/scripts/install.sh" | sudo sh
```

### 2. Via Cargo

Install from [crates.io](https://crates.io/crates/versatiles_glyphs) using the Rust package manager:

```bash
cargo install versatiles_glyphs
```

### 3. From Source

To build the latest (potentially prereleased) version:

```bash
git clone https://github.com/versatiles-org/versatiles-glyphs-rs.git
cd versatiles-glyphs-rs
cargo build --release
```

The compiled binary will be located at `target/release/versatiles_glyphs`.

## Usage

`versatiles_glyphs` provides three main subcommands: `recurse`, `merge`, `debug`.

### Subcommand: `recurse`

Recursively scans fonts from one or more directories or files, converting them into glyph sets:

```bash
versatiles_glyphs recurse ./font/ -o ./glyphs/
```

If a directory contains a `fonts.json` (like [this example](https://github.com/versatiles-org/versatiles-fonts/blob/main/fonts/Noto%20Sans/fonts.json)), it uses the files from that JSON instead of a raw file scan. An entry either lists the files of one font, or declares a family and the families that fill in the characters it lacks:

```json
[
	{ "family": "Noto Sans", "fallbacks": ["Noto Sans Arabic", "Noto Sans JP"] },
	{ "name": "Fira Sans Regular", "sources": ["Fira Sans - Regular.ttf", "Noto Sans Arabic - Regular.ttf"] }
]
```

A family entry makes a font of every face of the family in the directory. Each font takes the face of every fallback family that fits it best, as CSS does: the same width, then the same style, then the nearest weight. An italic face falls back to the upright face of its own family first, and to an upright fallback face if a fallback family has no italic.

Output follows the [VersaTiles frontend specification](https://docs.versatiles.org/compendium/specification_frontend.html#folder-assets-glyphs):

<pre>
📂 glyphs/
├── 📂 {font_id}/
│   └── 📄 {start}-{end}.pbf
├── 📄 font_families.json
└── 📄 index.json
</pre>

Every font gets all 256 ranges of the Basic Multilingual Plane (`0-255` … `65280-65535`), empty ones included, so that MapLibre doesn't log a missing file for each. Beyond it, only the ranges the font covers are written, e.g. `127744-127999` for emoji; MapLibre GL JS 6 requests these too.

Every run needs an output: a directory with `-o` or `--output-directory`, or a TAR archive with `-t` or `--tar` (see below). A missing directory is created. If the directory exists and is not empty, the command stops, so a mistyped path never deletes anything. Add `--force` to replace the directory and everything in it:

```bash
versatiles_glyphs recurse ./font/ -o ../web/glyphs --force
```

`--force` never replaces the current directory, a directory containing it, or the home directory.

Generate a TAR archive instead of directories, with `-t` or `--tar`:

```bash
versatiles_glyphs recurse ./font/ --tar | gzip -9 > glyphs.tar.gz
```

Fonts often share fallback files, e.g. an italic face that falls back to the upright CJK fonts. With `--link-duplicates`, a range whose glyphs all come from the same source files as a range that was already written is rendered only once and written as a hardlink:

```bash
versatiles_glyphs recurse ./font/ --tar --link-duplicates | gzip -9 > glyphs.tar.gz
```

This avoids duplicate data that gzip can't detect, but whoever reads the tar must support hardlink entries.

Before rendering, `recurse` prints each font it will render and the number of its source files. To check how the files are grouped, or what a `fonts.json` does, without rendering anything, use `--dry-run`. It needs no output and prints every font with its source files, in order of precedence, and the family, weight, width and style read from each:

```bash
versatiles_glyphs recurse ./font/ --dry-run
```

```
FONT / FILE                       FAMILY            WEIGHT  WIDTH   STYLE
…
noto_sans_regular_italic
  Noto Sans - Italic.ttf          Noto Sans         400     normal  italic
  Noto Sans - Regular.ttf         Noto Sans         400     normal  normal
  Noto Sans Arabic - Regular.ttf  Noto Sans Arabic  400     normal  normal
```

Variable fonts are rendered in their default instance only, e.g. only the regular weight, and the tool prints a warning for each. To render other weights or widths, make static instances first, e.g. with [`fonttools varLib.instancer`](https://fonttools.readthedocs.io/en/latest/varLib/instancer.html).

### Subcommand: `merge`

Merges one or more font files into a single font, e.g. when a font is split into several files for different scripts:

```bash
versatiles_glyphs merge -o ./glyphs/noto_sans_regular/ font.ttf font_arabic.ttf font_chinese.ttf
```

All files are merged into one font, regardless of their names. If several files contain the same character, the file listed first wins. The glyph ranges are written directly into the output directory, without a font directory, `index.json` or `font_families.json`:

<pre>
📂 noto_sans_regular/
└── 📄 {start}-{end}.pbf
</pre>

It supports the same `--output-directory`, `--force`, `--tar` and `--dry-run` options.

### Option: `--sdf-step`

Both `recurse` and `merge` accept `--sdf-step <N>` (1, 2, 4, 8, 16, 32 or 64), which rounds every SDF value to the nearest multiple of `N`:

```bash
versatiles_glyphs recurse ./font/ --tar --sdf-step 4 | gzip -9 > glyphs.tar.gz
```

Each SDF byte covers 1/32 px of distance, and gzip compresses that fine gradient poorly. Coarser steps compress much better, but lose precision. This may be visible at large `text-size` or wide `text-halo-width`. Values `0` (fully outside), `192` (on the outline) and `255` are preserved. The default `1` keeps the output unchanged.

To judge the visual impact, [compare two steps side by side](https://versatiles.org/versatiles-glyphs-rs/sdf-step.html): with large text, wide halos, and a pixel view of single glyphs.

Size of the merged Noto Sans test fonts (`testdata/Noto Sans`, 37.7 MB as tar):

| `--sdf-step` | precision | tar.gz | brotli |
|---|---|---|---|
| 1 (default) | 1/32 px | 21.7 MB (100 %) | 14.4 MB (100 %) |
| 2 | 1/16 px | 18.0 MB (83 %) | 11.8 MB (82 %) |
| 4 | 1/8 px | 14.1 MB (65 %) | 9.2 MB (64 %) |
| 8 | 1/4 px | 10.8 MB (50 %) | 7.0 MB (49 %) |
| 16 | 1/2 px | 8.0 MB (37 %) | 5.0 MB (35 %) |
| 32 | 1 px | 5.6 MB (26 %) | 3.5 MB (25 %) |
| 64 | 2 px | 3.4 MB (16 %) | 2.1 MB (15 %) |

### Subcommand: `debug`

Loads an existing directory of `*.pbf` files and returns an overview of all glyphs as CSV or TSV:

```bash
versatiles_glyphs debug glyphs/noto_sans_regular
```

The returned columns are:
```text
codepoint,width,height,left,top,advance,bitmap_size
```

## Development Notes

### Documentation

You can find the latest documentation at [docs.rs/versatiles_glyphs](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/).

### Quick Overview

- Font files are added to a [`FontManager`](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/font/struct.FontManager.html), which scans their [metadata](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/font/struct.FontMetadata.html) and [parses the font name](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/font/fn.parse_font_name.html) to guess the font family, style, weight, width …
- Font files of the same font (e.g. when a font is split into multiple files, each for a different language) are combined in a [`FontWrapper`](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/font/struct.FontWrapper.html).
- The [`FontManager`](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/font/struct.FontManager.html) can [render all glyphs and write them](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/font/struct.FontManager.html#method.render_glyphs) to one of two [`Writer`](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/writer/trait.Writer.html)s: [`FileWriter`](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/writer/struct.FileWriter.html) or [`TarWriter`](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/writer/struct.TarWriter.html)
- Glyphs are rendered per [`GlyphBlock`](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/font/struct.GlyphBlock.html). Each block contains a maximum of 256 glyphs. Blocks and the glyphs within them are rendered in parallel, and written in a deterministic order.
- Arabic presentation forms missing from a font's `cmap` are [synthesized](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/font/fn.synthesize_arabic_forms.html) by shaping their letters with `rustybuzz`.
- A single glyph is rendered with [`render_glyph`](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/render/struct.Renderer.html#method.render_glyph) from [`Renderer::new_precise()`](https://docs.rs/versatiles_glyphs/latest/versatiles_glyphs/render/struct.Renderer.html#method.new_precise).

### Font Metrics & Precision

Since no official SDF-glyph spec for all metrics could be found, most references come from:

- [sdf-glyph-foundry](https://github.com/mapbox/sdf-glyph-foundry/blob/master/include/mapbox/glyph_foundry_impl.hpp)
- [fontnik](https://github.com/mapbox/fontnik/blob/master/lib/sdf.js)
- [tiny-sdf](https://github.com/mapbox/tiny-sdf)
- [maplibre-gl-js](https://github.com/maplibre/maplibre-gl-js/blob/main/src/render/glyph_manager.ts).

### Testing Online

Every new release is showcased at [versatiles.org/versatiles-glyphs-rs](https://versatiles.org/versatiles-glyphs-rs/).
The [`--sdf-step` comparison](https://versatiles.org/versatiles-glyphs-rs/sdf-step.html) renders the same texts with different SDF steps.
If you’d like to expand or alter characters tested, [edit `labels.js`](https://github.com/versatiles-org/versatiles-glyphs-rs/blob/main/pages/web/assets/labels.js).

### Local Web Testing

1. Run the build script: `./pages/build.sh` (renders the test fonts once per SDF step, which takes a minute or two)
2. Serve the `./pages/web/` directory (e.g., using `npx http-server -sc0`, `python3 -m http.server` or `cargo install basic-http-server`)
3. Visit it in your browser to check changes.

## Contributing

Issues and pull requests are always welcome. Join the community by reporting bugs, improving documentation, or adding new features!

## License

This project is distributed under the [Unlicense](https://unlicense.org/). Essentially, you can do whatever you want with the code—no attribution required.
