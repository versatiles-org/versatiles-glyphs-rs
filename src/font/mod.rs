//! Font parsing, management, and metadata.
//!
//! This module offers:
//!
//! - Low-level constructs for reading and parsing individual font files ([`FontFileEntry`]).  
//! - The parts of a font that glyphs are rendered from ([`GlyphSource`]).
//! - Structures to represent glyph blocks ([`GlyphBlock`]) and build indices ([`build_index_json`], [`build_font_families_json`]).  
//! - A high-level [`FontManager`] for orchestrating multiple fonts, rendering, and metadata.  
//! - Metadata extraction utilities ([`FontMetadata`] and [`parse_font_name`]) to identify the font’s
//!   family, style, weight, width, and codepoints.  
//! - Synthesis of Arabic presentation forms a font only reaches through GSUB ([`synthesize_arabic_forms`]).  
//! - Font matching ([`closest_face`]) to pick the fallback face that fits a face best.
//! - A [`FontWrapper`] to combine multiple files into one logical font (e.g., different languages).  

mod arabic_forms;
mod cmap;
mod face_matching;
mod file_entry;
mod glyph_block;
mod glyph_source;
mod index_files;
mod manager;
mod metadata;
mod parse_font_name;
#[cfg(test)]
mod rendering_tests;
#[cfg(test)]
mod test_font;
mod wrapper;

#[allow(unused_imports)]
pub use arabic_forms::{synthesize_arabic_forms, GlyphPart, SynthesizedGlyph};
#[allow(unused_imports)]
pub use face_matching::closest_face;
pub use file_entry::FontFileEntry;
pub use glyph_block::{GlyphBlock, GLYPH_BLOCK_SIZE};
pub use glyph_source::GlyphSource;
#[allow(unused_imports)]
pub use index_files::{build_font_families_json, build_index_json};
pub use manager::FontManager;
pub use metadata::FontMetadata;
#[allow(unused_imports)]
pub use parse_font_name::parse_font_name;
pub use wrapper::FontWrapper;
