//! WebAssembly bindings of [`versatiles_glyphs`], to render SDF glyphs in the browser and
//! in Node, published to npm as `@versatiles/glyphs`.
//!
//! ```js
//! const font = Font.load([regular, arabic, cjk]); // earlier files win, like `merge`
//! font.ranges();                                  // range starts that have glyphs
//! font.renderRange(1536, { sdfStep: 4 });         // the file 1536-1791.pbf
//! ```
//!
//! A range is rendered per call, so a tool renders only the ranges it needs. The module is
//! single-threaded; to render several ranges in parallel, use one module per Web Worker.

use js_sys::{Object, Reflect, Uint8Array};
use versatiles_glyphs::{
	font::{FontFileEntry, FontWrapper, GlyphBlock, GLYPH_BLOCK_SIZE},
	render::{Renderer, MAX_SDF_STEP},
};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(typescript_custom_section)]
const RENDER_OPTIONS: &str = r#"
/** Options of `Font.renderRange`. */
export interface RenderOptions {
	/** Quantize SDF values to multiples of this step: 1 (default), 2, 4, 8, 16, 32 or 64. */
	sdfStep?: number;
}
"#;

/// The highest Unicode code point.
const MAX_CODEPOINT: u32 = 0x10_FFFF;

/// A font made of one or more font files. If several files contain the same character, the
/// file listed first wins, as with the `merge` command of the CLI.
#[wasm_bindgen]
pub struct Font {
	font: FontWrapper,
}

#[wasm_bindgen]
impl Font {
	/// Loads a font from the bytes of one or more font files (`.ttf` or `.otf`).
	///
	/// Throws if no file is given or a file is not a font.
	pub fn load(files: Vec<Uint8Array>) -> Result<Font, JsError> {
		if files.is_empty() {
			return Err(JsError::new("Font.load needs at least one font file"));
		}
		let mut font = FontWrapper::default();
		for (index, file) in files.iter().enumerate() {
			let entry = FontFileEntry::new(file.to_vec())
				.map_err(|err| JsError::new(&format!("font file {index}: {err:#}")))?;
			font.add_file(entry);
		}
		Ok(Font { font })
	}

	/// The name of the font, from its first file, e.g. `"Noto Sans Regular"`.
	#[wasm_bindgen(getter)]
	pub fn name(&self) -> String {
		self
			.font
			.get_metadata()
			.map(|meta| meta.generate_name())
			.unwrap_or_default()
	}

	/// The first code points of the ranges that contain glyphs, in ascending order,
	/// e.g. `[0, 256, 1536]`.
	///
	/// The CLI also writes every other range of the Basic Multilingual Plane (below 65536),
	/// as a range without glyphs. `renderRange` renders those, too.
	pub fn ranges(&self) -> Vec<u32> {
		self
			.font
			.get_blocks()
			.iter()
			.filter(|block| !block.is_empty())
			.map(|block| block.start_index)
			.collect()
	}

	/// Renders the range of 256 code points from `start`, returning the bytes of the file
	/// `{start}-{start + 255}.pbf`, as the CLI writes it. A range without glyphs gives a
	/// file with only its name and range.
	///
	/// `options.sdfStep` quantizes the SDF values like `--sdf-step` of the CLI: 1 (default),
	/// 2, 4, 8, 16, 32 or 64.
	///
	/// Throws if `start` is not a multiple of 256 within Unicode, or for an invalid option.
	#[wasm_bindgen(js_name = renderRange)]
	pub fn render_range(
		&self,
		start: u32,
		#[wasm_bindgen(unchecked_optional_param_type = "RenderOptions")] options: Option<Object>,
	) -> Result<Vec<u8>, JsError> {
		if !start.is_multiple_of(GLYPH_BLOCK_SIZE) || start > MAX_CODEPOINT {
			return Err(JsError::new(&format!(
				"start must be a multiple of {GLYPH_BLOCK_SIZE} up to {MAX_CODEPOINT}, but is {start}"
			)));
		}
		let renderer = Renderer::new_precise()
			.with_sdf_step(sdf_step(options.as_ref())?)
			.map_err(|err| JsError::new(&format!("{err:#}")))?;

		let empty = GlyphBlock::new(start);
		let blocks = self.font.get_blocks();
		let block = blocks
			.iter()
			.find(|block| block.start_index == start)
			.unwrap_or(&empty);
		block
			.render(&renderer, false)
			.map_err(|err| JsError::new(&format!("{err:#}")))
	}
}

/// Reads `options.sdfStep`, which is 1 if `options` or the property is missing.
fn sdf_step(options: Option<&Object>) -> Result<u8, JsError> {
	let Some(options) = options else {
		return Ok(1);
	};
	let value = Reflect::get(options, &JsValue::from_str("sdfStep"))
		.map_err(|_| JsError::new("can't read options.sdfStep"))?;
	if value.is_undefined() {
		return Ok(1);
	}
	match value.as_f64() {
		Some(step) if step.fract() == 0.0 && (1.0..=f64::from(MAX_SDF_STEP)).contains(&step) => {
			Ok(step as u8)
		}
		_ => Err(JsError::new(&format!(
			"options.sdfStep must be a power of two from 1 to {MAX_SDF_STEP}"
		))),
	}
}
