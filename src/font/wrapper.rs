//! Manages a collection of one or more [`FontFileEntry`] instances that represent a logical font.
//!
//! This wrapper abstracts multiple font files that share the same "family" identity
//! (for example, different languages). It provides methods to load font
//! data from file paths, retrieve metadata, and generate glyph blocks for rendering.

use super::{FontFileEntry, FontMetadata, GlyphBlock, GLYPH_BLOCK_SIZE};
use anyhow::{Context, Result};
use std::path::PathBuf;

/// The highest Unicode code point.
const MAX_CODEPOINT: u32 = 0x10_FFFF;

/// A wrapper around one or more [`FontFileEntry`] instances.
/// Each [`FontWrapper`] is effectively a "logical" font that can span
/// multiple font files (e.g., for different languages).
#[derive(Debug, Default)]
pub struct FontWrapper {
	/// Collection of all font files that share the same logical font identity.
	pub files: Vec<FontFileEntry>,
}

impl FontWrapper {
	/// Adds a single [`FontFileEntry`] to this wrapper.
	pub fn add_file(&mut self, file: FontFileEntry) {
		self.files.push(file);
	}

	/// Adds multiple font files by reading them from the given file paths.
	///
	/// # Errors
	///
	/// Returns an error if reading or parsing any of the font files fails.
	pub fn add_paths(&mut self, sources: &[PathBuf]) -> Result<()> {
		for path in sources {
			self.files.push(FontFileEntry::from_path(path)?);
		}
		Ok(())
	}

	/// Gathers all codepoints from every contained [`FontFileEntry`], grouping them
	/// into [`GlyphBlock`]s of size [`GLYPH_BLOCK_SIZE`].
	///
	/// This is essential for rendering, as each block corresponds to a `.pbf` file
	/// covering a particular range of Unicode codepoints.
	///
	/// A block is emitted for **every** 256-codepoint range of the Basic Multilingual
	/// Plane (`0-255` … `65280-65535`), even when this font contains no glyphs in that
	/// range. Mapbox GL / MapLibre request ranges on demand and treat a missing file
	/// (HTTP 404) as an error, logging a console warning per codepoint. Emitting an
	/// empty `.pbf` (a font stack with only its range, see [`GlyphBlock::render`]) for
	/// uncovered ranges turns that 404 into a valid empty response, so the client silently
	/// falls back instead of warning.
	///
	/// Beyond the BMP (`0x10000` … `0x10FFFF`), only the ranges this font covers are
	/// emitted, e.g. `127744-127999` for emoji. MapLibre GL JS 6 requests these ranges too,
	/// but placeholders for all 4,096 of them would be too many files for too little gain.
	/// MapLibre Native and older clients never request them.
	pub fn get_blocks(&self) -> Vec<GlyphBlock<'_>> {
		/// Number of 256-codepoint blocks covering the Basic Multilingual Plane.
		const BMP_BLOCK_COUNT: u32 = 0x1_0000 / GLYPH_BLOCK_SIZE;
		/// Number of 256-codepoint blocks covering all of Unicode.
		const BLOCK_COUNT: u32 = (MAX_CODEPOINT + 1) / GLYPH_BLOCK_SIZE;

		let mut blocks = (0..BLOCK_COUNT)
			.map(|i| GlyphBlock::new(i * GLYPH_BLOCK_SIZE))
			.collect::<Vec<GlyphBlock<'_>>>();

		// For each file, for each codepoint, place the codepoint into its corresponding block.
		// The first file wins. Glyphs a file maps in `cmap` are placed before synthesized
		// ones, so a later file that maps a presentation form beats an earlier file that
		// could only synthesize it.
		for synthesized in [false, true] {
			for font_file in &self.files {
				for &codepoint in &font_file.metadata.codepoints {
					if codepoint > MAX_CODEPOINT
						|| font_file.synthesized.contains_key(&codepoint) != synthesized
					{
						continue;
					}
					let block_index = (codepoint / GLYPH_BLOCK_SIZE) as usize;
					let char_index = (codepoint % GLYPH_BLOCK_SIZE) as u8;
					blocks[block_index].set_glyph_font(char_index, font_file);
				}
			}
		}

		// Keep every BMP block, and the other blocks only if they have glyphs.
		blocks.retain(|block| {
			block.start_index < BMP_BLOCK_COUNT * GLYPH_BLOCK_SIZE || !block.is_empty()
		});
		blocks
	}

	/// Returns the sorted, deduplicated codepoints of all contained font files
	/// that are rendered by [`Self::get_blocks`], i.e. all valid Unicode code points
	/// (`<= 0x10FFFF`).
	pub fn get_codepoints(&self) -> Vec<u32> {
		let mut codepoints = self
			.files
			.iter()
			.flat_map(|file| file.metadata.codepoints.iter().copied())
			.filter(|&codepoint| codepoint <= MAX_CODEPOINT)
			.collect::<Vec<u32>>();
		codepoints.sort_unstable();
		codepoints.dedup();
		codepoints
	}

	/// Returns the [`FontMetadata`] of the first font file in this wrapper.
	///
	/// # Errors
	///
	/// Returns an error if this wrapper has no files.
	pub fn get_metadata(&self) -> Result<&FontMetadata> {
		Ok(&self
			.files
			.first()
			.context("FontWrapper has no files")?
			.metadata)
	}
}

impl From<FontFileEntry> for FontWrapper {
	/// Creates a new [`FontWrapper`] from a single [`FontFileEntry`].
	fn from(file: FontFileEntry) -> Self {
		let mut font = FontWrapper::default();
		font.add_file(file);
		font
	}
}

impl TryFrom<&[PathBuf]> for FontWrapper {
	type Error = anyhow::Error;

	/// Attempts to create a new [`FontWrapper`] from a slice of file paths.
	///
	/// # Errors
	///
	/// Returns an error if reading or parsing any of the font files fails.
	fn try_from(paths: &[PathBuf]) -> Result<Self> {
		let mut font = FontWrapper::default();
		font.add_paths(paths)?;
		Ok(font)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	// Helper function to create a FontFileEntry from a known valid test font.
	fn create_test_font_file_entry() -> FontFileEntry {
		FontFileEntry::new(include_bytes!("../../testdata/Fira Sans - Regular.ttf").to_vec()).unwrap()
	}

	#[test]
	fn test_add_file_and_get_metadata() {
		let wrapper = FontWrapper::from(create_test_font_file_entry());
		let metadata = wrapper.get_metadata().unwrap();
		assert_eq!(
            format!("{metadata:?}", ),
            "FontMetadata { family: Fira Sans, style: normal, weight: 400, width: normal, codepoints: 1686 }"
        );
	}

	#[test]
	fn test_get_codepoints_merges_files_and_keeps_astral() {
		let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/Noto Sans");
		let latin = FontWrapper::try_from(&[dir.join("Noto Sans - Regular.ttf")][..]).unwrap();
		let merged = FontWrapper::try_from(
			&[
				dir.join("Noto Sans - Regular.ttf"),
				dir.join("Noto Sans Arabic - Regular.ttf"),
			][..],
		)
		.unwrap();

		// Noto Sans contains codepoints beyond the BMP, which are rendered too.
		assert!(latin.get_codepoints().iter().any(|&cp| cp > 0xFFFF));
		assert_eq!(latin.get_codepoints(), latin.files[0].metadata.codepoints);

		// Arabic letters only come from the second file.
		assert!(!latin.get_codepoints().contains(&0x0627));
		let codepoints = merged.get_codepoints();
		assert!(codepoints.contains(&0x0627));
		assert!(codepoints.contains(&0x0041));
		assert!(
			codepoints.windows(2).all(|w| w[0] < w[1]),
			"sorted and unique"
		);
	}

	#[test]
	fn test_mapped_glyphs_beat_synthesized_ones() {
		let testdata = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata");
		let gsub_only = testdata.join("Arabic Forms Test - Regular.ttf");
		let mapped = testdata.join("Noto Sans/Noto Sans Arabic - Regular.ttf");
		let wrapper = FontWrapper::try_from(&[gsub_only, mapped][..]).unwrap();
		assert!(wrapper.files[0].synthesized.contains_key(&0xFE92));

		let blocks = wrapper.get_blocks();
		let source = |codepoint: u32| {
			let block = &blocks[(codepoint / GLYPH_BLOCK_SIZE) as usize];
			let file = block.glyphs[&((codepoint % GLYPH_BLOCK_SIZE) as u8)];
			wrapper
				.files
				.iter()
				.position(|f| std::ptr::eq(f, file))
				.unwrap()
		};
		// Letters come from the first file, the medial BEH from the file that maps it.
		assert_eq!(source(0x0628), 0);
		assert_eq!(source(0xFE92), 1);
	}

	#[test]
	fn test_get_metadata_empty_wrapper_errors() {
		let wrapper = FontWrapper::default();
		let err = wrapper.get_metadata().unwrap_err();
		assert!(err.to_string().contains("FontWrapper has no files"));
	}

	#[test]
	fn test_add_paths_missing_file_errors() {
		let mut wrapper = FontWrapper::default();
		let err = wrapper
			.add_paths(&[PathBuf::from("/nonexistent.ttf")])
			.unwrap_err();
		assert!(err.to_string().contains("reading font file"));
	}

	#[test]
	fn test_add_paths_invalid_font_errors() {
		// Create a temp file with garbage bytes that won't parse as a font.
		let dir = tempfile::tempdir().unwrap();
		let bad = dir.path().join("garbage.ttf");
		std::fs::write(&bad, b"not a font").unwrap();

		let mut wrapper = FontWrapper::default();
		let err = format!("{:#}", wrapper.add_paths(&[bad]).unwrap_err());
		// The error names the file and the cause.
		assert!(err.contains("parsing font file"), "{err}");
		assert!(err.contains("garbage.ttf"), "{err}");
		assert!(err.contains("Could not parse font data"), "{err}");
	}

	#[test]
	fn test_try_from_paths_creates_wrapper() {
		let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/Fira Sans - Regular.ttf");
		let wrapper = FontWrapper::try_from(&[path][..]).unwrap();
		assert_eq!(wrapper.files.len(), 1);
		assert_eq!(wrapper.get_metadata().unwrap().family, "Fira Sans");
	}

	#[test]
	fn test_try_from_paths_propagates_errors() {
		let err = FontWrapper::try_from(&[PathBuf::from("/nonexistent.ttf")][..]).unwrap_err();
		assert!(err.to_string().contains("reading font file"));
	}

	#[test]
	fn test_get_blocks() {
		let wrapper = FontWrapper::from(create_test_font_file_entry());
		let blocks = wrapper.get_blocks();

		// Every BMP range (0-255 … 65280-65535) is emitted, empty or not, so the
		// client never receives a 404 for an in-range codepoint.
		assert_eq!(blocks.len(), 256);
		assert!(blocks.iter().all(|b| b.start_index % GLYPH_BLOCK_SIZE == 0));
		assert!(blocks.iter().all(|b| b.start_index < 0x1_0000));

		// The populated ranges (and their glyph counts) still match the font's coverage;
		// all other ranges are present but empty.
		let mut populated = blocks
			.iter()
			.filter(|b| !b.glyphs.is_empty())
			.map(|b| (b.start_index, b.glyphs.len()))
			.collect::<Vec<_>>();
		populated.sort_unstable();

		assert_eq!(
			populated,
			[
				(0, 192),
				(256, 256),
				(512, 219),
				(768, 177),
				(1024, 240),
				(1280, 48),
				(3584, 1),
				(7424, 20),
				(7680, 157),
				(7936, 233),
				(8192, 67),
				(8448, 28),
				(8704, 16),
				(8960, 5),
				(9472, 2),
				(11264, 7),
				(42752, 14),
				(43776, 1),
				(64256, 2),
				(65024, 1)
			]
		);

		// The Tibetan range (U+0F00–0FFF → 3840-4095) is now present as an empty block,
		// which is exactly the 404 case reported by MapLibre.
		let tibetan = blocks.iter().find(|b| b.start_index == 3840).unwrap();
		assert!(tibetan.glyphs.is_empty());
	}
}
