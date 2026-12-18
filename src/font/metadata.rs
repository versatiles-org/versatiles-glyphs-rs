//! Metadata extraction and analysis for font files.
//!
//! This module defines [`FontMetadata`] and provides functionality for
//! gathering name, family, style, weight, width, and codepoint coverage
//! information from a [`FontRef`].

use anyhow::{Context, Result};
use skrifa::{raw::TableProvider, string::StringId, FontRef, GlyphId, MetadataProvider};
use std::{collections::HashSet, fmt::Debug};

use super::{cmap::unicode_subtables, parse_font_name::parse};

/// Stores extracted font properties such as `family`, `style`, and `weight`,
/// along with a set of all supported codepoints.
pub struct FontMetadata {
	/// The raw font name (may include style and other descriptors).
	///
	/// Read by the `commands::recurse` module in the bin target; the lib never
	/// reads it, hence the `#[allow(dead_code)]`.
	#[allow(dead_code)]
	pub name: String,
	/// The family portion of the font name (e.g. "Noto Sans"), with script words like
	/// "Arabic" removed, so that the files of a font split by script share one family.
	pub family: String,
	/// The family as the font names it, without weight and width words but with script
	/// words (e.g. "Noto Sans Arabic"). A family in a `fonts.json` refers to this name.
	///
	/// Read by the `commands::recurse` module in the bin target; the lib never
	/// reads it, hence the `#[allow(dead_code)]`.
	#[allow(dead_code)]
	pub exact_family: String,
	/// All codepoints supported by this font.
	pub codepoints: Vec<u32>,
	/// Font style, typically "normal" or "italic".
	pub style: String,
	/// Numerical weight (e.g. 400 for Regular, 700 for Bold, etc.).
	pub weight: u16,
	/// Width descriptor, often "normal", "condensed", or "expanded".
	pub width: String,
}

impl FontMetadata {
	/// Generates a human-readable name, including family, width, weight, and style.
	///
	/// For example, a font with `family = "Noto Sans"`, `weight = 400`,
	/// `width = "normal"`, and `style = "normal"` produces `"Noto Sans Regular"`.
	pub fn generate_name(&self) -> String {
		let mut name = self.family.clone();
		if self.width != "normal" {
			name = format!("{name} {}", self.width);
		}

		let weight = match self.weight {
			100 => "Thin",
			200 => "ExtraLight",
			300 => "Light",
			400 => "Regular",
			500 => "Medium",
			600 => "SemiBold",
			700 => "Bold",
			800 => "ExtraBold",
			900 => "Black",
			_ => "Unknown",
		};
		name = format!("{name} {weight}");

		if self.style != "normal" {
			name = format!("{name} {}", self.style);
		}

		name
	}
}

impl Debug for FontMetadata {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(
			f,
			"FontMetadata {{ family: {}, style: {}, weight: {}, width: {}, codepoints: {} }}",
			self.family,
			self.style,
			self.weight,
			self.width,
			self.codepoints.len()
		)
	}
}

impl TryFrom<&FontRef<'_>> for FontMetadata {
	type Error = anyhow::Error;

	/// Attempts to build a [`FontMetadata`] from a [`FontRef`],
	/// extracting properties like family name, style, weight, width, and codepoints.
	fn try_from(font: &FontRef) -> Result<Self> {
		// The English name if there is one, as most fonts have only English names.
		let get = |id: StringId| {
			font
				.localized_strings(id)
				.english_or_first()
				.map(|name| name.to_string())
				.unwrap_or_default()
		};

		let name = get(StringId::FAMILY_NAME);
		let ps_name = get(StringId::POSTSCRIPT_NAME);
		let (family, style, weight, width) = parse(&name, &ps_name, true);
		let (exact_family, ..) = parse(&name, &ps_name, false);

		// Every code point that any Unicode subtable maps. Fonts usually have a BMP subtable
		// and a full one that repeats it, but a code point in only one of them still counts.
		font.cmap().context("Font has no cmap table")?;
		let mut codepoints = HashSet::<u32>::new();
		for subtable in unicode_subtables(font) {
			// A code point mapped to glyph 0 (.notdef) has no glyph of its own, and one that
			// is no character, like a surrogate, can't appear in text.
			codepoints.extend(
				subtable
					.iter()
					.filter(|&(codepoint, glyph)| {
						glyph != GlyphId::NOTDEF && char::from_u32(codepoint).is_some()
					})
					.map(|(codepoint, _)| codepoint),
			);
		}
		let mut codepoints = codepoints.into_iter().collect::<Vec<u32>>();
		codepoints.sort_unstable();

		Ok(FontMetadata {
			name,
			family,
			exact_family,
			codepoints,
			style,
			weight,
			width,
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_load_fira() {
		const FIRA: &[u8] = include_bytes!("../../testdata/Fira Sans - Regular.ttf");
		let face = FontRef::new(FIRA).unwrap();
		let metadata = FontMetadata::try_from(&face).unwrap();
		assert_eq!(metadata.family, "Fira Sans");
		assert_eq!(metadata.generate_name(), "Fira Sans Regular");
		assert_eq!(metadata.codepoints.len(), 1686);
	}

	#[test]
	fn test_load_noto() {
		const NOTO: &[u8] = include_bytes!("../../testdata/Noto Sans/Noto Sans - Regular.ttf");
		let face = FontRef::new(NOTO).unwrap();
		let metadata = FontMetadata::try_from(&face).unwrap();
		assert_eq!(metadata.family, "Noto Sans");
		assert_eq!(metadata.generate_name(), "Noto Sans Regular");
		assert_eq!(metadata.codepoints.len(), 3094);
	}

	/// The metadata of Fira Sans with the `name` table made of `records`.
	fn with_names(records: &[(u16, u16, u16, u16, &str)]) -> FontMetadata {
		use crate::font::test_font::{name_table, with_table};
		const FIRA: &[u8] = include_bytes!("../../testdata/Fira Sans - Regular.ttf");
		let data = with_table(FIRA, b"name", &name_table(records));
		FontMetadata::try_from(&FontRef::new(&data).unwrap()).unwrap()
	}

	#[test]
	fn test_english_name_wins() {
		// The French family name comes last in the table, but the English one is used.
		let metadata = with_names(&[
			(3, 1, 0x0409, 1, "Name Test"),
			(3, 1, 0x0409, 6, "NameTest-Bold"),
			(3, 1, 0x040C, 1, "Test de nom"),
		]);
		assert_eq!(metadata.name, "Name Test");
		assert_eq!(metadata.generate_name(), "Name Test Bold");
	}

	#[test]
	fn test_first_name_without_english() {
		let metadata = with_names(&[
			(3, 1, 0x0407, 1, "Schrift Test"),
			(3, 1, 0x0407, 6, "SchriftTest-Light"),
			(3, 1, 0x040C, 1, "Test de police"),
		]);
		assert_eq!(metadata.generate_name(), "Schrift Test Light");
	}

	#[test]
	fn test_macintosh_name() {
		// Old fonts may name themselves only on the Macintosh platform, in Mac Roman.
		let metadata = with_names(&[(1, 0, 0, 1, "Mac Test"), (1, 0, 0, 6, "MacTest-Black")]);
		assert_eq!(metadata.generate_name(), "Mac Test Black");
	}

	#[test]
	fn test_no_names() {
		let metadata = with_names(&[]);
		assert_eq!(metadata.name, "");
		assert_eq!(metadata.generate_name(), " Regular");
	}

	#[test]
	fn test_coverage_edge_cases() {
		use crate::font::{
			test_font::{cmap_table, with_table},
			GlyphSource,
		};
		const FIRA: &[u8] = include_bytes!("../../testdata/Fira Sans - Regular.ttf");
		let cmap = cmap_table(&[
			// Unicode, full repertoire: 'A' maps to .notdef, 'B' and 'C' to glyphs, and so does
			// a surrogate, which is no character.
			(
				0,
				4,
				&[(0x41, 0x41, 0), (0x42, 0x43, 5), (0xD800, 0xD800, 7)],
			),
			// Windows symbol: symbol codes, not characters.
			(3, 0, &[(0x42, 0x44, 9), (0xF041, 0xF041, 9)]),
			// Windows, full repertoire: adds 'E' and a supplementary-plane character.
			(
				3,
				10,
				&[(0x42, 0x42, 6), (0x45, 0x45, 8), (0x1F600, 0x1F600, 10)],
			),
		]);
		let data = with_table(FIRA, b"cmap", &cmap);
		let font = FontRef::new(&data).unwrap();
		let metadata = FontMetadata::try_from(&font).unwrap();
		assert_eq!(metadata.codepoints, [0x42, 0x43, 0x45, 0x1F600]);

		// Glyphs come from the same subtables, the first one that maps a code point winning.
		let source = GlyphSource::new(&font).unwrap();
		let glyph = |codepoint| source.glyph_id(codepoint).map(|id| id.to_u32());
		assert_eq!(glyph(0x41), None);
		assert_eq!(glyph(0x42), Some(5));
		assert_eq!(glyph(0x44), None);
		assert_eq!(glyph(0x45), Some(8));
		assert_eq!(glyph(0xD800), None);
		assert_eq!(glyph(0xF041), None);
		assert_eq!(glyph(0x1F600), Some(10));
	}

	#[test]
	fn test_no_cmap() {
		use crate::font::test_font::with_table;
		const FIRA: &[u8] = include_bytes!("../../testdata/Fira Sans - Regular.ttf");
		// An empty table is no cmap at all.
		let data = with_table(FIRA, b"cmap", &[]);
		let err = FontMetadata::try_from(&FontRef::new(&data).unwrap())
			.err()
			.unwrap();
		assert_eq!(err.to_string(), "Font has no cmap table");
	}
}
