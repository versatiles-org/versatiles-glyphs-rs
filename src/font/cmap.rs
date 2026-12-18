//! Which `cmap` subtables map characters: [`unicode_subtables`].

use skrifa::{
	raw::{
		tables::cmap::{CmapSubtable, PlatformId},
		TableProvider,
	},
	FontRef, GlyphId,
};

/// The subtables of `font`'s `cmap` that map Unicode code points, in table order: every
/// subtable of the Unicode platform, and on Windows the BMP encoding (1) and the full
/// repertoire (10) in format 12 or 13. Empty if the font has no `cmap`.
///
/// A Windows symbol subtable (encoding 0) maps symbol codes, not characters, so it is left
/// out. HarfBuzz and skrifa's `Charmap` prefer it over all others, so a font with both would
/// map its characters through the symbol subtable there and find none of them.
///
/// The coverage of a font ([`FontMetadata::codepoints`](super::FontMetadata::codepoints))
/// and the glyphs rendered for it ([`GlyphSource`](super::GlyphSource)) both come from these
/// subtables, so every covered code point has a glyph and vice versa.
pub fn unicode_subtables<'a>(font: &FontRef<'a>) -> Vec<CmapSubtable<'a>> {
	let Ok(cmap) = font.cmap() else {
		return Vec::new();
	};
	cmap
		.encoding_records()
		.iter()
		.filter_map(|record| {
			let subtable = record.subtable(cmap.offset_data()).ok()?;
			let unicode = match record.platform_id() {
				PlatformId::Unicode => true,
				PlatformId::Windows => {
					record.encoding_id() == 1
						|| (record.encoding_id() == 10
							&& matches!(
								subtable,
								CmapSubtable::Format12(_) | CmapSubtable::Format13(_)
							))
				}
				_ => false,
			};
			unicode.then_some(subtable)
		})
		.collect()
}

/// The glyph the first of `subtables` that maps `codepoint` maps it to. A mapping to glyph 0
/// (`.notdef`) doesn't count: it means the font has no glyph for the code point.
pub fn map_codepoint(subtables: &[CmapSubtable], codepoint: u32) -> Option<GlyphId> {
	subtables
		.iter()
		.filter_map(|subtable| subtable.map_codepoint(codepoint))
		.find(|&glyph| glyph != GlyphId::NOTDEF)
}
