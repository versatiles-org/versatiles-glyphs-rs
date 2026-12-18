//! Metadata extraction and analysis for font files.
//!
//! This module defines [`FontMetadata`] and provides functionality for
//! gathering name, family, style, weight, width, and codepoint coverage
//! information from a [`FontRef`].

use anyhow::{Context, Result};
use skrifa::{
	raw::{
		tables::cmap::{CmapSubtable, PlatformId},
		TableProvider,
	},
	string::StringId,
	FontRef, GlyphId, MetadataProvider,
};
use std::{collections::HashSet, fmt::Debug};

use super::parse_font_name::parse;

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
		let cmap = font.cmap().context("Font has no cmap table")?;
		let mut codepoints = HashSet::<u32>::new();
		for record in cmap.encoding_records() {
			let Ok(subtable) = record.subtable(cmap.offset_data()) else {
				continue;
			};
			if is_unicode(record.platform_id(), record.encoding_id(), &subtable) {
				// A code point mapped to glyph 0 (.notdef) has no glyph of its own.
				codepoints.extend(
					subtable
						.iter()
						.filter(|(_, glyph)| *glyph != GlyphId::NOTDEF)
						.map(|(codepoint, _)| codepoint),
				);
			}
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

/// Whether a cmap subtable maps Unicode code points: any subtable of the Unicode platform,
/// and on Windows the BMP encoding (1) or the full repertoire (10) in format 12 or 13.
fn is_unicode(platform: PlatformId, encoding: u16, subtable: &CmapSubtable) -> bool {
	match platform {
		PlatformId::Unicode => true,
		PlatformId::Windows => {
			encoding == 1
				|| (encoding == 10
					&& matches!(
						subtable,
						CmapSubtable::Format12(_) | CmapSubtable::Format13(_)
					))
		}
		_ => false,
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
}
