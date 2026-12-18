use super::{
	limits::{fit_factor, GlyphTooLarge},
	renderer_dummy::renderer_dummy,
	renderer_precise::renderer_precise,
	ring_builder::RingBuilder,
	RenderResult, BUFFER, GLYPH_SIZE,
};
use crate::{
	font::{GlyphPart, GlyphSource},
	geometry::{Point, Rings},
	protobuf::PbfGlyph,
};
use anyhow::{ensure, Result};

/// The largest allowed SDF quantization step, see [`Renderer::with_sdf_step`].
pub const MAX_SDF_STEP: u8 = 64;

#[derive(Debug, Clone)]
enum RendererMode {
	Precise,
	Dummy,
}

#[derive(Debug, Clone)]
/// A renderer for creating signed distance fields (SDF) from glyph outlines.
pub struct Renderer {
	mode: RendererMode,
	sdf_step: u8,
}

impl Renderer {
	/// Creates a new renderer with the specified mode.
	pub fn new(dummy: bool) -> Self {
		if dummy {
			Renderer::new_dummy()
		} else {
			Renderer::new_precise()
		}
	}
	/// Creates a new renderer with the precise mode.
	pub fn new_precise() -> Self {
		Renderer {
			mode: RendererMode::Precise,
			sdf_step: 1,
		}
	}
	/// Creates a new renderer with the dummy mode. This mode generates empty bitmaps and is used for testing.
	pub fn new_dummy() -> Self {
		Renderer {
			mode: RendererMode::Dummy,
			sdf_step: 1,
		}
	}

	/// Sets the quantization step for SDF values.
	///
	/// Every SDF value is rounded to the nearest multiple of `step` (capped at 255),
	/// which makes the bitmaps compress much better at the cost of precision:
	/// with a radius of 8 px, one byte step is 1/32 px, so a step of 4 means 1/8 px.
	/// `0` stays `0`, and `192` (exactly on the outline) and `255` remain reachable.
	/// A step of `1` (the default) keeps the output unchanged.
	///
	/// # Errors
	///
	/// Returns an error unless `step` is a power of two from 1 to [`MAX_SDF_STEP`].
	pub fn with_sdf_step(mut self, step: u8) -> Result<Self> {
		ensure!(
			step.is_power_of_two() && step <= MAX_SDF_STEP,
			"SDF step must be a power of two from 1 to {MAX_SDF_STEP}, but is {step}"
		);
		self.sdf_step = step;
		Ok(self)
	}

	/// Prepares the geometry and compute bounding box data for rendering.
	///
	/// This method:
	/// - Computes the bounding box for the given `rings`.
	/// - Adjusts it by adding a `BUFFER` on all sides.
	/// - Translates the outline to ensure it starts at `(0, 0)`.
	/// - Produces a [`RenderResult`] with the computed width, height,
	///   and coordinate offsets.
	///
	/// Returns [`None`] if the bounding box is empty (e.g., no outline data).
	///
	/// # Errors
	///
	/// Returns [`GlyphTooLarge`] if the glyph's metrics, with `advance`, exceed MapLibre
	/// Native's limits. That's checked before anything is allocated.
	///
	/// # Bbox rounding
	///
	/// The float bbox is converted to integer pixel bounds with `floor` on
	/// `min` and `ceil` on `max`, so the integer cell always *contains* the
	/// float bbox. The trade-off is that the actual outline can sit up to 1
	/// pixel inside each edge — see the [module-level docs](super) for the
	/// full discussion of this rounding artifact and why `BUFFER` is only
	/// 3 pixels even though the SDF gradient extends to 8.
	fn prepare_glyph(
		&self,
		rings: &Rings,
		advance: u32,
	) -> Result<Option<RenderResult>, GlyphTooLarge> {
		let bbox = rings.get_bbox();

		if bbox.is_empty() {
			GlyphTooLarge::check(0, 0, 0, 0, advance)?;
			return Ok(None);
		}

		// floor/ceil: the integer cell containing `bbox`. In `i64` and saturating, so the
		// absurd coordinates of a broken font can't overflow before they are checked.
		let left = bbox.min.x.floor() as i64;
		let bottom = bbox.min.y.floor() as i64;
		let right = bbox.max.x.ceil() as i64;
		let top = bbox.max.y.ceil() as i64;
		GlyphTooLarge::check(
			right.saturating_sub(left),
			top.saturating_sub(bottom),
			left,
			top - GLYPH_SIZE as i64,
			advance,
		)?;

		// The check limits every value to a few hundred pixels, so they fit in `i32`.
		// The bitmap is the content cell, padded by BUFFER pixels on every side for the SDF.
		let x0 = left as i32 - BUFFER;
		let y0 = bottom as i32 - BUFFER;
		let x1 = right as i32 + BUFFER;
		let y1 = top as i32 + BUFFER;

		Ok(Some(RenderResult {
			x0,
			y1,
			x1,
			y0,
			width: (x1 - x0) as u32,
			height: (y1 - y0) as u32,
			bitmap: None,
		}))
	}

	/// Renders a single glyph to a [`PbfGlyph`], given a font's [`GlyphSource`],
	/// a Unicode `index` (`char::from_u32`) and a rendering backend (`renderer`).
	///
	/// This process outlines the glyph, scales it, and uses the provided renderer
	/// to create a signed distance field (SDF). The SDF is then converted
	/// into a [`PbfGlyph`]. If no SDF is produced, an empty glyph is returned.
	///
	/// # Return
	///
	/// Returns `Ok(None)` if no corresponding glyph index can be found in `source`. A glyph
	/// beyond MapLibre Native's limits is shrunk to fit, see [`RenderedGlyph::shrunk`].
	///
	/// # Errors
	///
	/// Returns [`GlyphTooLarge`] if the glyph doesn't fit even after shrinking, e.g. because
	/// a broken font has non-finite coordinates. Its SDF is not computed then.
	pub fn render_glyph(
		&self,
		source: &GlyphSource,
		index: u32,
	) -> Result<Option<RenderedGlyph>, GlyphTooLarge> {
		let Some(glyph_id) = source.glyph_id(index) else {
			return Ok(None);
		};
		let advance = source.advance(glyph_id) as i32;
		let part = GlyphPart {
			glyph_id,
			x: 0,
			y: 0,
		};
		self.render_parts(source, index, &[part], advance).map(Some)
	}

	/// Renders the code point `index` drawn from one or more glyphs of `source`, each
	/// moved by its offset, with `advance` in font units. Used for glyphs that a font
	/// draws through shaping, see [`crate::font::SynthesizedGlyph`].
	///
	/// A glyph beyond MapLibre Native's limits is shrunk to fit, see [`RenderedGlyph::shrunk`].
	///
	/// # Errors
	///
	/// Returns [`GlyphTooLarge`] if the glyph doesn't fit even after shrinking, e.g. because
	/// a broken font has non-finite coordinates. Its SDF is not computed then.
	pub fn render_parts(
		&self,
		source: &GlyphSource,
		index: u32,
		parts: &[GlyphPart],
		advance: i32,
	) -> Result<RenderedGlyph, GlyphTooLarge> {
		let scale = GLYPH_SIZE as f64 / source.units_per_em() as f64;

		let mut rings = Rings::new();
		for part in parts {
			let mut builder = RingBuilder::default();
			source.draw(part.glyph_id, &mut builder);
			let mut part_rings = builder.into_rings();
			if part.x != 0 || part.y != 0 {
				part_rings.translate(&Point::new(part.x as f64, part.y as f64));
			}
			rings.rings.append(&mut part_rings.rings);
		}

		// `* 0.95` matches the empirical scale used by other Mapbox-spec glyph
		// pipelines (e.g. fontnik) so renderings line up with existing tiles.
		let mut advance_float = advance.max(0) as f64 * scale * 0.95;
		let mut advance = advance_float.round() as u32;

		if rings.is_empty() {
			return Ok(match GlyphTooLarge::check(0, 0, 0, 0, advance) {
				Ok(()) => RenderedGlyph::new(PbfGlyph::empty(index, advance), None),
				Err(too_large) => {
					let advance = fit_factor(&rings.get_bbox(), advance_float) * advance_float;
					GlyphTooLarge::check(0, 0, 0, 0, advance.round() as u32)?;
					let glyph = PbfGlyph::empty(index, advance.round() as u32);
					RenderedGlyph::new(glyph, Some(too_large))
				}
			});
		}

		rings.scale(scale);

		// `advance` in the PBF must be an integer, but `advance_float` rarely
		// is. We absorb half the rounding error by translating the outline by
		// `dx` (≤ ±0.25 px) so it stays visually centered inside the integer
		// advance cell. This sub-pixel shift is what makes the outline land at
		// non-integer positions and feeds into the bbox rounding artifact
		// described in `prepare_glyph` below.
		let mut dx = (advance as f64 - advance_float) / 2.0;
		rings.translate(&Point::new(dx, 0.0));

		let mut shrunk = None;
		let prepared = match self.prepare_glyph(&rings, advance) {
			Ok(prepared) => prepared,
			Err(too_large) => {
				// Shrink the outline and the advance around the origin, then place the
				// outline in the new advance cell as above.
				rings.translate(&Point::new(-dx, 0.0));
				let factor = fit_factor(&rings.get_bbox(), advance_float);
				rings.scale(factor);
				advance_float *= factor;
				advance = advance_float.round() as u32;
				dx = (advance as f64 - advance_float) / 2.0;
				rings.translate(&Point::new(dx, 0.0));
				shrunk = Some(too_large);
				self.prepare_glyph(&rings, advance).map_err(|_| too_large)?
			}
		};

		let Some(mut glyph) = prepared else {
			return Ok(RenderedGlyph::new(PbfGlyph::empty(index, advance), shrunk));
		};

		// Render the SDF
		match self.mode {
			RendererMode::Precise => renderer_precise(&mut glyph, rings, self.sdf_step),
			RendererMode::Dummy => renderer_dummy(&mut glyph),
		}

		// Shift the SDF output to re-base the glyph
		glyph.y1 -= GLYPH_SIZE;

		Ok(RenderedGlyph::new(
			glyph.into_pbf_glyph(index, advance),
			shrunk,
		))
	}
}

/// A glyph rendered by [`Renderer`].
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedGlyph {
	/// The glyph, ready to be written.
	pub glyph: PbfGlyph,

	/// The metrics the glyph had before it was shrunk to fit MapLibre Native's limits, or
	/// [`None`] if it fit as it was. See [`GlyphTooLarge`].
	pub shrunk: Option<GlyphTooLarge>,
}

impl RenderedGlyph {
	fn new(glyph: PbfGlyph, shrunk: Option<GlyphTooLarge>) -> Self {
		Self { glyph, shrunk }
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::{geometry::Ring, utils::bitmap_as_ascii_art};

	const TEST_FONT: &[u8] = include_bytes!("../../testdata/Fira Sans - Regular.ttf");

	fn test_source() -> GlyphSource<'static> {
		GlyphSource::new(&skrifa::FontRef::new(TEST_FONT).unwrap()).unwrap()
	}

	fn get_glyph(index: u32) -> PbfGlyph {
		let source = test_source();
		let renderer = Renderer::new_precise();
		let glyph = renderer
			.render_glyph(&source, index)
			.unwrap()
			.unwrap()
			.glyph;

		if let Some(bitmap) = &glyph.bitmap {
			assert_eq!(bitmap.len() as u32, (glyph.width + 6) * (glyph.height + 6));
		}

		glyph
	}

	fn as_art(glyph: &PbfGlyph) -> Vec<String> {
		bitmap_as_ascii_art(glyph.bitmap.as_ref().unwrap(), glyph.width as usize + 6)
	}

	/// FNV-1a hash of the metrics and bitmaps of all Fira Sans glyphs in U+0000–U+024F.
	fn hash_rendered_glyphs(renderer: &Renderer) -> u64 {
		let source = test_source();
		let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
		let mut feed = |bytes: &[u8]| {
			for &b in bytes {
				hash ^= b as u64;
				hash = hash.wrapping_mul(0x0100_0000_01b3);
			}
		};
		for index in 0..0x250 {
			if let Some(RenderedGlyph { glyph: g, shrunk }) =
				renderer.render_glyph(&source, index).unwrap()
			{
				assert_eq!(shrunk, None);
				feed(&g.id.to_le_bytes());
				feed(&g.width.to_le_bytes());
				feed(&g.height.to_le_bytes());
				feed(&g.left.to_le_bytes());
				feed(&g.top.to_le_bytes());
				feed(&g.advance.to_le_bytes());
				feed(g.bitmap.as_deref().unwrap_or_default());
			}
		}
		hash
	}

	#[test]
	fn test_precise_output_is_unchanged() {
		// Golden value: any change to the precise renderer's output changes this hash.
		assert_eq!(
			format!("{:016x}", hash_rendered_glyphs(&Renderer::new_precise())),
			"3493bd77e2ea540c"
		);
	}

	#[test]
	fn test_sdf_step_one_is_unchanged() {
		let renderer = Renderer::new_precise().with_sdf_step(1).unwrap();
		assert_eq!(
			format!("{:016x}", hash_rendered_glyphs(&renderer)),
			"3493bd77e2ea540c"
		);
	}

	#[test]
	fn test_with_sdf_step_validation() {
		for step in [1, 2, 4, 8, 16, 32, 64] {
			assert!(
				Renderer::new_precise().with_sdf_step(step).is_ok(),
				"{step}"
			);
		}
		for step in [0, 3, 6, 100, 128, 255] {
			let err = Renderer::new_precise().with_sdf_step(step).unwrap_err();
			assert!(err.to_string().contains("power of two"), "{step}");
		}
	}

	#[test]
	fn test_sdf_step_quantizes_bitmaps_only() {
		let source = test_source();
		let render_all = |renderer: &Renderer| {
			(0x20..0x180)
				.filter_map(|index| renderer.render_glyph(&source, index).unwrap())
				.map(|rendered| rendered.glyph)
				.collect::<Vec<_>>()
		};
		let exact = render_all(&Renderer::new_precise());

		for step in [2u8, 4, 8, 16, 32, 64] {
			let quantized = render_all(&Renderer::new_precise().with_sdf_step(step).unwrap());
			assert_eq!(exact.len(), quantized.len());
			let mut changed = false;

			for (a, b) in exact.iter().zip(&quantized) {
				// Metrics are unaffected.
				assert_eq!(
					(a.id, a.width, a.height, a.left, a.top, a.advance),
					(b.id, b.width, b.height, b.left, b.top, b.advance)
				);

				let (Some(bitmap_a), Some(bitmap_b)) = (&a.bitmap, &b.bitmap) else {
					assert_eq!(a.bitmap, b.bitmap);
					continue;
				};
				assert_eq!(bitmap_a.len(), bitmap_b.len());

				for (&va, &vb) in bitmap_a.iter().zip(bitmap_b) {
					// Every value is a multiple of the step, or 255.
					assert!(vb % step == 0 || vb == 255, "step {step}: value {vb}");
					// … and at most half a step away from the exact value.
					assert!(
						(va as i32 - vb as i32).abs() <= step as i32 / 2,
						"step {step}: {va} -> {vb}"
					);
					changed |= va != vb;
				}
			}
			assert!(changed, "step {step} should change some values");
		}
	}

	#[test]
	fn test_render_glyph_32() {
		let glyph = get_glyph(32);

		assert_eq!(glyph.width, 0);
		assert_eq!(glyph.height, 0);
		assert_eq!(glyph.left, 0);
		assert_eq!(glyph.top, 0);
		assert_eq!(glyph.advance, 6);
		assert!(glyph.bitmap.is_none());
	}

	#[test]
	fn test_render_glyph_65() {
		let glyph = get_glyph(65);

		assert_eq!(glyph.width, 14);
		assert_eq!(glyph.height, 17);
		assert_eq!(glyph.left, 0);
		assert_eq!(glyph.top, -7);
		assert_eq!(glyph.advance, 13);
		assert_eq!(
			as_art(&glyph),
			[
				"            ░░░░░░░░░░░░░░░░            ",
				"          ░░░░▒▒▒▒▒▒▒▒▒▒░░░░░░          ",
				"        ░░░░▒▒▒▒▒▒▒▒▒▒▒▒▒▒░░░░          ",
				"        ░░░░▒▒▒▒▓▓▓▓▓▓▓▓▒▒▒▒░░░░        ",
				"        ░░░░▒▒▒▒▓▓▓▓▓▓▓▓▒▒▒▒░░░░        ",
				"      ░░░░▒▒▒▒▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░░░        ",
				"      ░░░░▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░░░      ",
				"      ░░░░▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░░░      ",
				"      ░░▒▒▒▒▓▓▓▓▓▓▒▒▓▓▓▓▓▓▒▒▒▒░░░░      ",
				"    ░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░░░    ",
				"    ░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░░░    ",
				"    ░░░░▒▒▓▓▓▓▓▓▒▒▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░░░    ",
				"  ░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒▒▒▒▒▓▓▓▓▓▓▒▒░░░░    ",
				"  ░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░░░  ",
				"  ░░░░▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░░░  ",
				"░░░░▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░░░  ",
				"░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒▒▒▒▒▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░░░",
				"░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒▒▒▒▒▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░░░",
				"░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░░░",
				"░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░░░░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░",
				"░░▒▒▒▒▒▒▒▒▒▒▒▒▒▒░░░░░░░░▒▒▒▒▒▒▒▒▒▒▒▒▒▒░░",
				"░░▒▒▒▒▒▒▒▒▒▒▒▒░░░░  ░░░░░░▒▒▒▒▒▒▒▒▒▒░░░░",
				"░░░░░░░░░░░░░░░░░░    ░░░░░░░░░░░░░░░░░░"
			]
		);
	}

	#[test]
	fn test_render_glyph_230() {
		let glyph = get_glyph(230);

		assert_eq!(glyph.width, 19);
		assert_eq!(glyph.height, 14);
		assert_eq!(glyph.left, 0);
		assert_eq!(glyph.top, -11);
		assert_eq!(glyph.advance, 19);
		assert_eq!(
			as_art(&glyph),
			[
				"      ░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░      ",
				"    ░░░░░░▒▒▒▒▒▒▒▒▒▒▒▒▒▒░░░░▒▒▒▒▒▒▒▒▒▒▒▒░░░░░░    ",
				"  ░░░░▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒░░░░  ",
				"  ░░░░▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░░░░░",
				"  ░░░░▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░░░",
				"  ░░░░▒▒▒▒▓▓▓▓▒▒▒▒▒▒▓▓▓▓▓▓▓▓▓▓▒▒▒▒▒▒▓▓▓▓▓▓▓▓▒▒▒▒░░",
				"  ░░░░▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▓▓▓▓▓▓▓▓▒▒▒▒▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░",
				"  ░░░░░░▒▒▒▒▒▒▒▒▒▒▒▒▒▒▓▓▓▓▓▓▒▒▒▒▒▒▒▒▒▒▓▓▓▓▓▓▒▒▒▒░░",
				"  ░░░░▒▒▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░",
				"░░░░▒▒▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░",
				"░░░░▒▒▒▒▓▓▓▓▓▓▓▓▒▒▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░",
				"░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒▒▒▒▒▓▓▓▓▓▓▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒░░",
				"░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒▒▒▒▒▓▓▓▓▓▓▓▓▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒░░░░",
				"░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒▒▒▒▒▓▓▓▓▓▓▓▓▒▒▒▒▒▒▒▒▒▒▓▓▒▒▒▒░░░░",
				"░░░░▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░",
				"░░░░▒▒▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▓▓▓▒▒▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▒▒▒▒▒▒░░",
				"  ░░░░▒▒▒▒▒▒▒▒▓▓▓▓▒▒▒▒▒▒▒▒▒▒▒▒▒▒▓▓▓▓▒▒▒▒▒▒▒▒▒▒░░░░",
				"    ░░░░▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒░░▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒░░░░░░  ",
				"      ░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░    ",
				"        ░░░░░░░░░░░░░░░░  ░░░░░░░░░░░░░░░░        "
			]
		);
	}

	#[test]
	fn test_render_glyph_96() {
		let glyph = get_glyph(96);

		assert_eq!(glyph.width, 7);
		assert_eq!(glyph.height, 5);
		assert_eq!(glyph.left, 0);
		assert_eq!(glyph.top, -4);
		assert_eq!(glyph.advance, 7);
		assert_eq!(
			as_art(&glyph),
			[
				"    ░░░░░░░░░░            ",
				"  ░░░░░░░░░░░░░░░░        ",
				"  ░░░░▒▒▒▒▒▒▒▒░░░░░░░░    ",
				"░░░░▒▒▒▒▒▒▒▒▒▒▒▒▒▒░░░░░░  ",
				"░░░░▒▒▒▒▓▓▓▓▓▓▒▒▒▒▒▒░░░░░░",
				"░░░░▒▒▓▓▓▓▓▓▓▓▓▓▒▒▒▒▒▒▒▒░░",
				"░░░░▒▒▒▒▒▒▓▓▓▓▓▓▓▓▓▓▒▒▒▒░░",
				"░░░░░░▒▒▒▒▒▒▒▒▒▒▓▓▒▒▒▒▒▒░░",
				"  ░░░░░░░░▒▒▒▒▒▒▒▒▒▒▒▒░░░░",
				"      ░░░░░░░░▒▒▒▒▒▒░░░░░░",
				"          ░░░░░░░░░░░░░░  "
			]
		);
	}

	/// `count` copies of "W" side by side, `spacing` font units apart, like a wide ligature.
	fn render_ws(renderer: &Renderer, count: i32, spacing: i32) -> RenderedGlyph {
		let source = test_source();
		let glyph_id = source.glyph_id('W' as u32).unwrap();
		let parts = (0..count)
			.map(|i| GlyphPart {
				glyph_id,
				x: i * spacing,
				y: 0,
			})
			.collect::<Vec<_>>();
		renderer
			.render_parts(&source, 0xE000, &parts, count * spacing)
			.unwrap()
	}

	/// Asserts that MapLibre Native accepts the glyph, and that its bitmap has the right size.
	fn assert_fits(glyph: &PbfGlyph) {
		assert!(glyph.width < 256 && glyph.height < 256, "{glyph:?}");
		assert!((-128..128).contains(&glyph.left), "{glyph:?}");
		assert!((-128..128).contains(&glyph.top), "{glyph:?}");
		assert!(glyph.advance < 256, "{glyph:?}");
		if let Some(bitmap) = &glyph.bitmap {
			assert_eq!(bitmap.len() as u32, (glyph.width + 6) * (glyph.height + 6));
		}
	}

	#[test]
	fn test_glyph_within_limits_is_unchanged() {
		// Fira Sans has 1000 units per em, so a "W" (~700 units) is ~17 px wide at 24 px.
		let rendered = render_ws(&Renderer::new_precise(), 10, 1000);
		assert_eq!(rendered.shrunk, None);
		assert!(rendered.glyph.width > 200, "{}", rendered.glyph.width);
		assert_fits(&rendered.glyph);
	}

	#[test]
	fn test_too_wide_glyph_is_shrunk_to_fit() {
		for renderer in [Renderer::new_precise(), Renderer::new_dummy()] {
			let RenderedGlyph { glyph, shrunk } = render_ws(&renderer, 12, 1000);
			let before = shrunk.unwrap();
			assert!(before.width >= 256 && before.advance >= 256, "{before:?}");
			assert_fits(&glyph);
			// Shrunk just enough, not more.
			assert!(glyph.width >= 250, "{glyph:?}");
			assert!(glyph.height < before.height as u32, "{glyph:?}");
		}
	}

	#[test]
	fn test_glyph_far_from_cursor_is_shrunk_to_fit() {
		let source = test_source();
		let glyph_id = source.glyph_id('W' as u32).unwrap();
		let renderer = Renderer::new_precise();
		let far = |x: i32, y: i32| {
			let part = GlyphPart { glyph_id, x, y };
			let rendered = renderer
				.render_parts(&source, 0xE000, &[part], 500)
				.unwrap();
			assert_fits(&rendered.glyph);
			rendered.shrunk
		};
		assert_eq!(far(0, 0), None);
		assert!(far(6000, 0).unwrap().left >= 128);
		assert!(far(-6000, 0).unwrap().left < -128);
		assert!(far(0, 6000).unwrap().top >= 128);
		assert!(far(0, -6000).unwrap().top < -128);
		// Absurd coordinates neither overflow nor end up beyond the limits.
		assert!(far(i32::MAX / 2, i32::MIN / 2).unwrap().left > 1_000_000);
	}

	#[test]
	fn test_empty_glyph_with_too_large_advance_is_shrunk() {
		let source = test_source();
		let renderer = Renderer::new_precise();
		// No parts: an empty glyph, which only has an advance.
		let rendered = renderer.render_parts(&source, 0x20, &[], 10_000).unwrap();
		assert_eq!((rendered.glyph.advance, rendered.shrunk), (228, None));
		let rendered = renderer.render_parts(&source, 0x20, &[], 20_000).unwrap();
		assert_eq!(rendered.glyph.advance, 254);
		assert_eq!(rendered.shrunk.unwrap().advance, 456);
	}

	#[test]
	fn test_prepare_glyph_checks_limits() {
		let renderer = Renderer::new_precise();
		let rings = |points: &[(f64, f64)]| {
			let mut ring = Ring::new();
			for &(x, y) in points {
				ring.add_point(Point::new(x, y));
			}
			let mut rings = Rings::new();
			rings.rings.push(ring);
			rings
		};
		let fits = rings(&[(0.0, 0.0), (254.0, 0.0), (254.0, 20.0)]);
		assert!(renderer.prepare_glyph(&fits, 100).unwrap().is_some());
		assert!(renderer.prepare_glyph(&fits, 256).is_err());
		let wide = rings(&[(0.0, 0.0), (255.5, 0.0), (255.5, 20.0)]);
		assert_eq!(renderer.prepare_glyph(&wide, 100).unwrap_err().width, 256);
		let absurd = rings(&[(-1e300, -1e300), (1e300, 1e300)]);
		let err = renderer.prepare_glyph(&absurd, 100).unwrap_err();
		assert_eq!((err.width, err.left), (i64::MAX, i64::MIN));
	}
}
