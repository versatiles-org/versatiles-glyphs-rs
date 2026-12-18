//! Builds variants of test fonts with replaced tables, for edge cases no real font in
//! `testdata/` has.

use skrifa::{FontRef, Tag};

/// `font` with the table `tag` holding `data`: replaced if the font has one, else added.
/// The table checksums are left at 0, which no reader checks.
pub fn with_table(font: &[u8], tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
	let font_ref = FontRef::new(font).unwrap();
	let mut tables = font_ref
		.table_directory
		.table_records()
		.iter()
		.map(|record| record.tag())
		.filter(|&t| t != Tag::new(tag))
		.map(|t| (t.to_be_bytes(), font_ref.table_data(t).unwrap().as_bytes()))
		.collect::<Vec<_>>();
	tables.push((*tag, data));
	tables.sort_by_key(|(t, _)| *t); // Records are sorted by tag.

	let mut out = font[..4].to_vec(); // sfntVersion
	out.extend((tables.len() as u16).to_be_bytes());
	out.extend([0; 6]); // searchRange, entrySelector, rangeShift: only for binary search
	let mut offset = 12 + 16 * tables.len();
	for (tag, data) in &tables {
		out.extend(tag);
		out.extend([0; 4]); // checksum
		out.extend((offset as u32).to_be_bytes());
		out.extend((data.len() as u32).to_be_bytes());
		offset += data.len().next_multiple_of(4);
	}
	for (_, data) in &tables {
		out.extend(*data);
		out.resize(out.len().next_multiple_of(4), 0);
	}
	out
}

/// A `name` table (format 0) with `records` of (platform, encoding, language, name ID, text),
/// which must be sorted as the specification requires. Text is UTF-16BE, or ASCII for the
/// Macintosh platform (1).
pub fn name_table(records: &[(u16, u16, u16, u16, &str)]) -> Vec<u8> {
	let strings = records
		.iter()
		.map(|&(platform, _, _, _, text)| match platform {
			1 => text.bytes().collect::<Vec<u8>>(),
			_ => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
		})
		.collect::<Vec<_>>();
	let mut out = Vec::new();
	out.extend(0u16.to_be_bytes()); // format
	out.extend((records.len() as u16).to_be_bytes());
	out.extend((6 + 12 * records.len() as u16).to_be_bytes()); // offset of the strings
	let mut offset = 0;
	for (&(platform, encoding, language, name_id, _), string) in records.iter().zip(&strings) {
		for value in [
			platform,
			encoding,
			language,
			name_id,
			string.len() as u16,
			offset,
		] {
			out.extend(value.to_be_bytes());
		}
		offset += string.len() as u16;
	}
	out.extend(strings.concat());
	out
}

/// A group of a format 12 `cmap` subtable: it maps the code points `start..=end` to the
/// glyphs from `glyph` on, as `(start, end, glyph)`.
pub type Group = (u32, u32, u32);

/// A `cmap` table with one format 12 subtable per entry of `subtables`: (platform,
/// encoding, groups).
pub fn cmap_table(subtables: &[(u16, u16, &[Group])]) -> Vec<u8> {
	let mut out = Vec::new();
	out.extend(0u16.to_be_bytes()); // version
	out.extend((subtables.len() as u16).to_be_bytes());
	let mut offset = 4 + 8 * subtables.len();
	for &(platform, encoding, groups) in subtables {
		out.extend(platform.to_be_bytes());
		out.extend(encoding.to_be_bytes());
		out.extend((offset as u32).to_be_bytes());
		offset += 16 + 12 * groups.len();
	}
	for &(_, _, groups) in subtables {
		out.extend(12u16.to_be_bytes()); // format
		out.extend(0u16.to_be_bytes()); // reserved
		out.extend((16 + 12 * groups.len() as u32).to_be_bytes()); // length
		out.extend(0u32.to_be_bytes()); // language
		out.extend((groups.len() as u32).to_be_bytes());
		for &(start, end, glyph) in groups {
			for value in [start, end, glyph] {
				out.extend(value.to_be_bytes());
			}
		}
	}
	out
}
