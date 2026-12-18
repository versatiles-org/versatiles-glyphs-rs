use super::{
	arabic_forms::{synthesize_arabic_forms, SynthesizedGlyph},
	metadata::FontMetadata,
	GlyphSource,
};
use crate::{
	protobuf::PbfGlyph,
	render::{RenderedGlyph, Renderer},
};
use anyhow::{Context, Result};
use skrifa::{FontRef, Tag};
use std::{
	collections::BTreeMap,
	hash::{DefaultHasher, Hash, Hasher},
	path::{Path, PathBuf},
	slice,
};
use ttf_parser::Face;

/// A font file: its raw bytes, the [`GlyphSource`] to render from, and the font's metadata.
pub struct FontFileEntry {
	/// What glyphs are rendered from. It borrows from `data`, so it is declared first and
	/// dropped first.
	///
	/// The `'static` is not true: it lives only as long as `data`. That's why this field is
	/// private and only handed out by [`Self::glyph_source`], with the lifetime of the borrow
	/// of `self`.
	glyph_source: GlyphSource<'static>,

	/// The metadata extracted from the font, such as name, style, and other descriptors.
	pub metadata: FontMetadata,

	/// Hash of the raw font bytes, identifying the source file by its content.
	///
	/// Two entries with the same hash contain the same font, so they render identical
	/// glyphs. Used to detect ranges that are identical across fonts.
	pub source_hash: u64,

	/// Arabic presentation forms the font does not map, drawn from its GSUB and GPOS.
	///
	/// Their code points are part of [`FontMetadata::codepoints`]. See
	/// [`synthesize_arabic_forms`].
	pub synthesized: BTreeMap<u32, SynthesizedGlyph>,

	/// The file the font was read from, if it came from a file (see [`Self::from_path`]).
	pub path: Option<PathBuf>,

	/// The raw font bytes that `glyph_source` borrows. Never read, changed or replaced after `new`.
	_data: Vec<u8>,
}

impl FontFileEntry {
	/// Creates a new [`FontFileEntry`] from raw bytes.
	///
	/// # Errors
	/// Returns an error if the font data fails to parse.
	pub fn new(data: Vec<u8>) -> Result<Self> {
		let mut hasher = DefaultHasher::new();
		data.hash(&mut hasher);
		let source_hash = hasher.finish();

		// SAFETY: `glyph_source` borrows the heap buffer of `data`, which is moved into the struct
		// next to it. The buffer stays valid and unchanged for as long as the struct lives:
		//   1. Moving a `Vec` moves only its pointer, never the buffer it points to.
		//   2. `_data` is private and never accessed again, so the buffer is never
		//      written, reallocated or freed while the struct lives.
		//   3. `glyph_source` is declared before `_data`, so it is dropped first.
		//   4. `glyph_source` is private, and `Self::glyph_source` returns it as
		//      `&GlyphSource<'s>`, where `'s` is the borrow of `self`. Nothing borrowing the
		//      buffer can outlive the struct.
		let bytes: &'static [u8] = unsafe { slice::from_raw_parts(data.as_ptr(), data.len()) };
		let font = FontRef::from_index(bytes, 0).context("Could not parse font data")?;
		let glyph_source = GlyphSource::new(&font).context("Could not parse font data")?;
		// Only for the Arabic forms, until they are shaped with harfrust (#23).
		let face = Face::parse(bytes, 0).context("Could not parse font data")?;
		let mut metadata = FontMetadata::try_from(&font)?;
		if is_variable(&font) {
			eprintln!(
				"warning: {:?} is a variable font, so only its default instance is rendered, as weight {}. To render other weights, make static instances first, e.g. with `fonttools varLib.instancer`.",
				metadata.generate_name(),
				metadata.weight
			);
		}
		let synthesized = synthesize_arabic_forms(&face);
		if !synthesized.is_empty() {
			metadata.codepoints.extend(synthesized.keys());
			metadata.codepoints.sort_unstable();
		}
		Ok(FontFileEntry {
			glyph_source,
			metadata,
			source_hash,
			synthesized,
			path: None,
			_data: data,
		})
	}

	/// Reads a font file and creates a [`FontFileEntry`] that remembers its path.
	///
	/// # Errors
	/// Returns an error if the file can't be read or the font data fails to parse.
	pub fn from_path(path: &Path) -> Result<Self> {
		let data = std::fs::read(path).with_context(|| format!("reading font file {path:?}"))?;
		let mut entry = Self::new(data).with_context(|| format!("parsing font file {path:?}"))?;
		entry.path = Some(path.to_path_buf());
		Ok(entry)
	}

	/// What glyphs are rendered from, borrowed for as long as `self` is.
	pub fn glyph_source(&self) -> &GlyphSource<'_> {
		&self.glyph_source
	}

	/// Renders the glyph for `codepoint`, from the font's `cmap` or, for an Arabic
	/// presentation form the font does not map, from its [`Self::synthesized`] glyphs.
	///
	/// A glyph beyond MapLibre Native's limits is shrunk to fit (see
	/// [`GlyphTooLarge`](crate::render::GlyphTooLarge)), with a warning that names the font
	/// and the code point.
	///
	/// Returns [`None`] if the font has no glyph for `codepoint`, or, with a warning, if the
	/// glyph doesn't fit even after shrinking.
	pub fn render_glyph(&self, renderer: &Renderer, codepoint: u32) -> Option<PbfGlyph> {
		let result = match self.synthesized.get(&codepoint) {
			Some(glyph) => renderer
				.render_parts(self.glyph_source(), codepoint, &glyph.parts, glyph.advance)
				.map(Some),
			None => renderer.render_glyph(self.glyph_source(), codepoint),
		};
		let name = || self.metadata.generate_name();
		match result {
			Ok(Some(RenderedGlyph {
				glyph,
				shrunk: Some(before),
			})) => {
				eprintln!(
					"warning: shrinking U+{codepoint:04X} of {:?} to {}×{} px with advance {}: {before}",
					name(),
					glyph.width,
					glyph.height,
					glyph.advance
				);
				Some(glyph)
			}
			Ok(rendered) => rendered.map(|rendered| rendered.glyph),
			Err(err) => {
				eprintln!("warning: skipping U+{codepoint:04X} of {:?}: {err}", name());
				None
			}
		}
	}
}

impl std::fmt::Debug for FontFileEntry {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.debug_struct("FontFileEntry")
			.field("path", &self.path)
			.field("metadata", &self.metadata)
			.field("source_hash", &self.source_hash)
			.field("synthesized", &self.synthesized.len())
			.finish_non_exhaustive()
	}
}

/// Whether `font` is a variable font, i.e. has an `fvar` table.
fn is_variable(font: &FontRef) -> bool {
	font.table_data(Tag::new(b"fvar")).is_some()
}

#[cfg(test)]
mod tests {
	use super::*;

	const FIRA: &[u8] = include_bytes!("../../testdata/Fira Sans - Regular.ttf");

	#[test]
	fn test_font_file_entry_new_with_valid_font() {
		let data = FIRA.to_vec();
		let entry = FontFileEntry::new(data).unwrap();
		assert_eq!(entry.metadata.codepoints.len(), 1686);
		assert_eq!(entry.metadata.generate_name(), "Fira Sans Regular");
	}

	#[test]
	fn test_source_hash_identifies_content() {
		let noto = include_bytes!("../../testdata/Noto Sans/Noto Sans - Regular.ttf");
		let a = FontFileEntry::new(FIRA.to_vec()).unwrap();
		let b = FontFileEntry::new(FIRA.to_vec()).unwrap();
		let c = FontFileEntry::new(noto.to_vec()).unwrap();
		assert_eq!(a.source_hash, b.source_hash);
		assert_ne!(a.source_hash, c.source_hash);
	}

	#[test]
	fn test_synthesized_forms_are_rendered() {
		let font = include_bytes!("../../testdata/Arabic Forms Test - Regular.ttf");
		let entry = FontFileEntry::new(font.to_vec()).unwrap();
		assert!(entry.synthesized.contains_key(&0xFE92));
		assert!(entry.metadata.codepoints.contains(&0xFE92));
		assert!(entry.metadata.codepoints.is_sorted());

		let renderer = Renderer::new_precise();
		let medial = entry.render_glyph(&renderer, 0xFE92).unwrap();
		let isolated = entry.render_glyph(&renderer, 0x0628).unwrap();
		assert_eq!(medial.id, 0xFE92);
		assert!(medial.bitmap.is_some());
		assert_ne!(medial.bitmap, isolated.bitmap);
		assert!(FontFileEntry::new(FIRA.to_vec())
			.unwrap()
			.synthesized
			.is_empty());
	}

	#[test]
	fn test_synthesized_forms_match_the_mapped_glyphs() {
		// The same font with and without its presentation forms in `cmap`.
		let gsub_only = include_bytes!("../../testdata/Arabic Forms Test - Regular.ttf");
		let mapped = include_bytes!("../../testdata/Noto Sans/Noto Sans Arabic - Regular.ttf");
		let gsub_only = FontFileEntry::new(gsub_only.to_vec()).unwrap();
		let mapped = FontFileEntry::new(mapped.to_vec()).unwrap();
		let renderer = Renderer::new_precise();

		for &codepoint in gsub_only.synthesized.keys() {
			let expected = mapped.glyph_source().glyph_id(codepoint);
			assert!(expected.is_some(), "{codepoint:04X}");
			assert_eq!(
				gsub_only.render_glyph(&renderer, codepoint),
				mapped.render_glyph(&renderer, codepoint),
				"{codepoint:04X}"
			);
		}
		assert_eq!(gsub_only.synthesized.len(), 250);
	}

	#[test]
	fn test_font_file_entry_new_with_invalid_font() {
		let invalid_data = vec![0x00, 0x01, 0x02];
		let result = FontFileEntry::new(invalid_data);
		assert_eq!(result.unwrap_err().to_string(), "Could not parse font data");
	}

	#[test]
	fn test_glyph_too_large_is_shrunk() {
		let mut entry = FontFileEntry::new(FIRA.to_vec()).unwrap();
		let glyph_id = entry.glyph_source().glyph_id('W' as u32).unwrap();
		// A "ligature" of twelve "W"s, ~290 px wide, beyond MapLibre Native's limits.
		let parts = (0..12)
			.map(|i| crate::font::GlyphPart {
				glyph_id,
				x: i * 1000,
				y: 0,
			})
			.collect();
		entry.synthesized.insert(
			0xE000,
			SynthesizedGlyph {
				parts,
				advance: 12_000,
			},
		);

		let renderer = Renderer::new_precise();
		let glyph = entry.render_glyph(&renderer, 0xE000).unwrap();
		assert!(glyph.width >= 250 && glyph.width < 256, "{}", glyph.width);
		assert!(glyph.advance < 256, "{}", glyph.advance);
		assert!(entry.render_glyph(&renderer, 'W' as u32).is_some());
	}

	/// `font` with an extra table `tag` holding `data`, inserted into the table directory.
	fn with_table(font: &[u8], tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
		let num_tables = u16::from_be_bytes([font[4], font[5]]) as usize;
		let records = |i: usize| &font[12 + 16 * i..28 + 16 * i];
		let offset = |r: &[u8]| u32::from_be_bytes([r[8], r[9], r[10], r[11]]);
		let mut out = font[..12].to_vec();
		out[4..6].copy_from_slice(&(num_tables as u16 + 1).to_be_bytes());
		// Every table moves back by the new 16-byte record; the new table goes at the end.
		let mut new_records = (0..num_tables)
			.map(|i| {
				let mut r = records(i).to_vec();
				r[8..12].copy_from_slice(&(offset(records(i)) + 16).to_be_bytes());
				r
			})
			.collect::<Vec<_>>();
		let mut record = tag.to_vec();
		record.extend([0; 4]);
		record.extend((font.len() as u32 + 16).to_be_bytes());
		record.extend((data.len() as u32).to_be_bytes());
		new_records.push(record);
		new_records.sort(); // Records are sorted by tag.
		out.extend(new_records.concat());
		out.extend(&font[12 + 16 * num_tables..]);
		out.extend(data);
		out
	}

	#[test]
	fn test_is_variable() {
		assert!(!is_variable(&FontRef::new(FIRA).unwrap()));

		let data = with_table(FIRA, b"fvar", &[0; 16]);
		assert!(is_variable(&FontRef::new(&data).unwrap()));
		let variable = FontFileEntry::new(data).unwrap();
		// Everything else is unchanged.
		assert_eq!(variable.metadata.generate_name(), "Fira Sans Regular");
		assert_eq!(variable.metadata.codepoints.len(), 1686);
	}
}
