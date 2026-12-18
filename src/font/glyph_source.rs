//! What the renderer reads from a font: [`GlyphSource`].

use super::cmap::{map_codepoint, unicode_subtables};
use anyhow::{ensure, Context, Result};
use skrifa::{
	outline::{pen::PathStyle, DrawSettings, OutlinePen},
	prelude::{LocationRef, Size},
	raw::{
		tables::{cmap::CmapSubtable, hmtx::Hmtx},
		TableProvider,
	},
	FontRef, GlyphId, MetadataProvider, OutlineGlyphCollection,
};

/// The parts of a font that glyphs are rendered from: its character map, outlines, advances
/// and em size. Made once per font, because finding these tables costs more than reading a
/// glyph from them.
#[derive(Clone)]
pub struct GlyphSource<'a> {
	cmap: Vec<CmapSubtable<'a>>,
	outlines: OutlineGlyphCollection<'a>,
	hmtx: Option<Hmtx<'a>>,
	units_per_em: u16,
}

impl<'a> GlyphSource<'a> {
	/// Finds the tables of `font` that glyphs are rendered from.
	///
	/// # Errors
	/// Returns an error if `font` has no `head` table or its em size is outside the range
	/// the OpenType specification allows (16 to 16384).
	pub fn new(font: &FontRef<'a>) -> Result<Self> {
		let units_per_em = font
			.head()
			.context("Font has no head table")?
			.units_per_em();
		ensure!(
			(16..=16384).contains(&units_per_em),
			"Font has an invalid em size of {units_per_em} units"
		);
		Ok(Self {
			cmap: unicode_subtables(font),
			outlines: font.outline_glyphs(),
			hmtx: font.hmtx().ok(),
			units_per_em,
		})
	}

	/// The glyph that the font maps `codepoint` to, if it is a character and mapped to a
	/// glyph other than `.notdef`. Exactly the code points in the font's
	/// [`FontMetadata::codepoints`](super::FontMetadata::codepoints) have one.
	pub fn glyph_id(&self, codepoint: u32) -> Option<GlyphId> {
		char::from_u32(codepoint)?;
		map_codepoint(&self.cmap, codepoint)
	}

	/// The horizontal advance of `glyph` in font units, or 0 if the font has none for it.
	pub fn advance(&self, glyph: GlyphId) -> u16 {
		self
			.hmtx
			.as_ref()
			.and_then(|hmtx| hmtx.advance(glyph))
			.unwrap_or(0)
	}

	/// The size of the em square in font units.
	pub fn units_per_em(&self) -> u16 {
		self.units_per_em
	}

	/// Whether `glyph` has an outline that draws anything. An empty glyph, like a space or a
	/// ZERO WIDTH JOINER, has none.
	pub fn has_outline(&self, glyph: GlyphId) -> bool {
		/// Notes whether anything was drawn.
		struct Drawn(bool);
		impl OutlinePen for Drawn {
			fn move_to(&mut self, _: f32, _: f32) {
				self.0 = true;
			}
			fn line_to(&mut self, _: f32, _: f32) {}
			fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
			fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
			fn close(&mut self) {}
		}
		let mut drawn = Drawn(false);
		self.draw(glyph, &mut drawn);
		drawn.0
	}

	/// Draws the outline of `glyph` in font units, unhinted, into `pen`. Draws nothing if the
	/// font has no outline for `glyph`, and stops early if the outline is broken.
	///
	/// A contour that starts with an off-curve point starts at the next on-curve point, as
	/// in HarfBuzz and in `ttf-parser`, which this replaced, so the outlines stayed the same.
	pub fn draw(&self, glyph: GlyphId, pen: &mut impl OutlinePen) {
		if let Some(outline) = self.outlines.get(glyph) {
			let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default())
				.with_path_style(PathStyle::HarfBuzz);
			// A broken outline draws what it can, like a glyph without one draws nothing.
			let _ = outline.draw(settings, pen);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use skrifa::outline::pen::SvgPen;

	const FIRA: &[u8] = include_bytes!("../../testdata/Fira Sans - Regular.ttf");

	#[test]
	fn test_glyph_source() {
		let source = GlyphSource::new(&FontRef::new(FIRA).unwrap()).unwrap();
		assert_eq!(source.units_per_em(), 1000);
		let a = source.glyph_id('A' as u32).unwrap();
		assert_eq!(source.advance(a), 573);
		assert_eq!(source.glyph_id(0xE000), None);
		assert_eq!(source.glyph_id(0xD800), None, "a surrogate is no character");

		let mut pen = SvgPen::default();
		source.draw(a, &mut pen);
		assert!(pen.to_string().starts_with('M'));
		let mut pen = SvgPen::default();
		source.draw(GlyphId::new(u32::MAX), &mut pen);
		assert_eq!(pen.to_string(), "");

		assert!(source.has_outline(a));
		assert!(!source.has_outline(source.glyph_id(' ' as u32).unwrap()));
		assert!(!source.has_outline(GlyphId::new(u32::MAX)));
	}

	#[test]
	fn test_invalid_em_size() {
		let mut font = FIRA.to_vec();
		let head = FontRef::new(FIRA)
			.unwrap()
			.table_directory
			.table_records()
			.iter()
			.find(|record| record.tag() == skrifa::Tag::new(b"head"))
			.unwrap()
			.offset() as usize;
		// unitsPerEm is at byte 18 of the head table.
		font[head + 18..head + 20].copy_from_slice(&8u16.to_be_bytes());
		let err = GlyphSource::new(&FontRef::new(&font).unwrap())
			.err()
			.unwrap();
		assert_eq!(err.to_string(), "Font has an invalid em size of 8 units");
	}
}
