use super::file_entry::FontFileEntry;
use crate::{protobuf::PbfGlyphs, render::Renderer};
use anyhow::Result;
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use std::collections::BTreeMap;

/// The number of glyphs in each block, corresponding to a range of 256 codepoints.
pub const GLYPH_BLOCK_SIZE: u32 = 256;

/// Represents a block of glyphs (up to 256) that can be rendered into a `.pbf` file.
/// Each block tracks which font file is responsible for each character.
pub struct GlyphBlock<'a> {
	/// The start of the codepoint range for this block.
	pub start_index: u32,
	/// A map from the codepoint offset (`0..=255`) to the [`FontFileEntry`] that provides the glyph.
	///
	/// Ordered, so glyphs are always rendered and serialized by ascending codepoint.
	pub glyphs: BTreeMap<u8, &'a FontFileEntry<'a>>,
}

impl<'a> GlyphBlock<'a> {
	/// Creates a new, empty [`GlyphBlock`] with the specified start index.
	///
	/// The block will cover the codepoints from `start_index` to
	/// `start_index + GLYPH_BLOCK_SIZE - 1`.
	pub fn new(start_index: u32) -> Self {
		GlyphBlock {
			start_index,
			glyphs: BTreeMap::new(),
		}
	}

	/// Associates a single character index (0–255) with a particular font file.
	///
	/// This indicates that the specified codepoint (based on `start_index + char_index`)
	/// will be rendered using the provided font face data.
	pub fn set_glyph_font(&mut self, char_index: u8, font: &'a FontFileEntry<'a>) {
		self.glyphs.entry(char_index).or_insert(font);
	}

	/// Returns the number of codepoints within this block that are mapped to a font.
	pub fn len(&self) -> usize {
		self.glyphs.len()
	}

	/// Returns `true` if no characters in this block are mapped to a font.
	///
	/// Pairs with [`Self::len`] (clippy's `len_without_is_empty` convention).
	/// Currently only called from tests, hence the `#[allow(dead_code)]`.
	#[allow(dead_code)]
	pub fn is_empty(&self) -> bool {
		self.glyphs.is_empty()
	}

	/// Returns a key that describes where every glyph of this block comes from:
	/// the block's start index, plus the [`FontFileEntry::source_hash`] for each codepoint.
	///
	/// Rendering is deterministic, so two blocks with the same key produce identical
	/// bytes, even if they belong to different fonts. Returns `None` for an empty block.
	pub fn source_key(&self) -> Option<(u32, Vec<(u8, u64)>)> {
		if self.glyphs.is_empty() {
			return None;
		}
		let sources = self
			.glyphs
			.iter()
			.map(|(char_index, font_entry)| (*char_index, font_entry.source_hash))
			.collect();
		Some((self.start_index, sources))
	}

	/// Provides a string representation of this block's codepoint range.
	fn range(&self) -> String {
		format!(
			"{}-{}",
			self.start_index,
			self.start_index + GLYPH_BLOCK_SIZE - 1
		)
	}

	/// Renders all glyphs in this block using the provided [`Renderer`].
	///
	/// A [`PbfGlyphs`] structure is created to store the glyph data, which is then serialized
	/// into a `Vec<u8>`. Its font stack carries the [`Self::name`] and the range (e.g. `0-255`)
	/// of this block, the two fields the glyph `.proto` of node-fontnik declares as `required`,
	/// so strict proto2 decoders read the file too. Glyphs are always stored in ascending
	/// codepoint order. If `parallel` is set, they are rendered in parallel with `rayon`.
	///
	/// # Errors
	///
	/// Returns an error if glyph rendering fails.
	pub fn render(&self, renderer: &Renderer, parallel: bool) -> Result<Vec<u8>> {
		let render = |(char_index, font_entry): (&u8, &&FontFileEntry)| {
			let codepoint = self.start_index + (*char_index as u32);
			font_entry.render_glyph(renderer, codepoint)
		};

		// `collect` keeps the codepoint order of the map, also when rendering in parallel.
		let rendered = if parallel {
			self
				.glyphs
				.par_iter()
				.filter_map(render)
				.collect::<Vec<_>>()
		} else {
			self.glyphs.iter().filter_map(render).collect::<Vec<_>>()
		};

		let mut glyphs = PbfGlyphs::new();
		glyphs.set_name_and_range(self.name(), self.range());
		for glyph in rendered {
			glyphs.push(glyph);
		}
		glyphs.into_vec()
	}

	/// The font stack name of this block: the names of the fonts its glyphs come from, in the
	/// order of their first codepoint and each once, joined by `", "`, e.g.
	/// `Fira Sans Regular, Noto Sans Regular`. It is empty for an empty block.
	///
	/// node-fontnik also joins names with `", "` when it combines ranges, but lists every
	/// input font in precedence order. This name depends only on the source files of the
	/// glyphs instead, so blocks with the same [`Self::source_key`] get the same bytes.
	pub fn name(&self) -> String {
		let mut names = Vec::<String>::new();
		for font_entry in self.glyphs.values() {
			let name = font_entry.metadata.generate_name();
			if !names.contains(&name) {
				names.push(name);
			}
		}
		names.join(", ")
	}

	/// Generates a filename for the `.pbf` file representing this block.
	///
	/// For instance, if the block covers `0–255`, the filename would be `0-255.pbf`.
	pub fn filename(&self) -> String {
		format!("{}.pbf", self.range())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const VALID_FONT: &[u8] = include_bytes!("../../testdata/Fira Sans - Regular.ttf");

	// Helper to create a FontFileEntry from the test font bytes.
	fn create_font_file_entry<'a>() -> FontFileEntry<'a> {
		FontFileEntry::new(VALID_FONT.to_vec()).expect("Valid font should parse")
	}

	#[test]
	fn test_new_and_set_char_font() {
		// Create a new GlyphBlock with start_index 0.
		let mut block = GlyphBlock::new(0);
		assert!(block.is_empty());
		assert_eq!(block.len(), 0);

		// Create a FontFileEntry from valid font data.
		let font_entry = create_font_file_entry();
		block.set_glyph_font(65, &font_entry);
		assert!(!block.is_empty());
		assert_eq!(block.len(), 1);
	}

	#[test]
	fn test_range_and_filename() {
		let start_index = 256;
		let block = GlyphBlock::new(start_index);

		let expected_range = format!("{}-{}", start_index, start_index + GLYPH_BLOCK_SIZE - 1);
		assert_eq!(block.range(), expected_range);
		assert_eq!(block.filename(), format!("{expected_range}.pbf"));
	}

	#[test]
	fn test_render_returns_data() {
		let mut block = GlyphBlock::new(0);
		let font_entry = create_font_file_entry();
		block.set_glyph_font(65, &font_entry);

		let render_result = block.render(&Renderer::new_dummy(), false);
		assert!(render_result.is_ok());
		let out_data = render_result.unwrap();
		assert!(!out_data.is_empty());
	}

	#[test]
	fn test_source_key() {
		let fira_a = create_font_file_entry();
		let fira_b = create_font_file_entry();
		let noto = FontFileEntry::new(
			include_bytes!("../../testdata/Noto Sans/Noto Sans - Regular.ttf").to_vec(),
		)
		.unwrap();

		let key = |start_index: u32, fonts: &[(u8, &FontFileEntry)]| {
			let mut block = GlyphBlock::new(start_index);
			for (char_index, font) in fonts {
				block.set_glyph_font(*char_index, font);
			}
			block.source_key()
		};

		// Empty blocks have no key.
		assert_eq!(key(0, &[]), None);

		// Same codepoints from files with the same content share a key.
		assert_eq!(
			key(0, &[(65, &fira_a), (66, &fira_a)]),
			key(0, &[(65, &fira_b), (66, &fira_b)])
		);

		// A different source, codepoint set, or range changes the key.
		let reference = key(0, &[(65, &fira_a), (66, &fira_a)]);
		assert_ne!(reference, key(0, &[(65, &fira_a), (66, &noto)]));
		assert_ne!(reference, key(0, &[(65, &fira_a)]));
		assert_ne!(reference, key(256, &[(65, &fira_a), (66, &fira_a)]));
	}

	#[test]
	fn test_render_empty_block_has_empty_name_and_its_range() {
		let block = GlyphBlock::new(3840);
		let data = block.render(&Renderer::new_dummy(), false).unwrap();
		assert_eq!(data, b"\x0a\x0d\x0a\x00\x12\x093840-4095");
	}

	#[test]
	fn test_render_writes_name_and_range() {
		use prost::Message;

		let mut block = GlyphBlock::new(256);
		let font_entry = create_font_file_entry();
		block.set_glyph_font(1, &font_entry);

		let data = block.render(&Renderer::new_dummy(), false).unwrap();
		let decoded = PbfGlyphs::decode(data.as_slice()).unwrap();
		assert_eq!(
			format!("{decoded:?}").split(", glyphs").next().unwrap(),
			"PbfGlyphs { stacks: [Fontstack { name: Some(\"Fira Sans Regular\"), range: Some(\"256-511\")"
		);
	}

	#[test]
	fn test_render_emits_glyphs_sorted_by_codepoint() {
		use prost::Message;

		let mut block = GlyphBlock::new(0);
		let font_entry = create_font_file_entry();
		for char_index in [122, 65, 100, 66, 90, 97] {
			block.set_glyph_font(char_index, &font_entry);
		}

		let data = block.render(&Renderer::new_dummy(), true).unwrap();
		let ids = PbfGlyphs::decode(data.as_slice())
			.unwrap()
			.into_glyphs()
			.iter()
			.map(|g| g.id)
			.collect::<Vec<_>>();
		assert_eq!(ids, [65, 66, 90, 97, 100, 122]);
	}
}
