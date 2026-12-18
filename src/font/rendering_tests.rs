//! Tests of rendered glyphs across fonts and font formats.
//!
//! The golden values pin the bytes of whole ranges, as versatiles_glyphs 0.12.0 rendered
//! them, so a change to the renderer or to the font crates (skrifa, harfrust) can't change
//! what map users see unnoticed.
//! `scripts/compare_glyphs.sh` checks all of versatiles-fonts the same way, but only when
//! someone runs it.
//!
//! Test fonts that need explaining:
//! - `Cubic Test - Regular.otf` and `Quadratic Test - Regular.ttf`: Source Sans 3 (Adobe,
//!   OFL) version 3.052, the OTF with CFF outlines and the TTF with glyf outlines. Both are
//!   subset to U+0020–U+007E without layout features and hinting, and renamed, because the
//!   OFL reserves the name "Source". Copyright and license notices are kept.
//! - `Arabic Forms Test - Regular.ttf`: see the tests of `synthesize_arabic_forms`.

use super::{FontFileEntry, GlyphSource};
use crate::{protobuf::PbfGlyph, render::Renderer};
use skrifa::FontRef;
use std::{ops::RangeInclusive, path::Path};

fn testdata(file: &str) -> Vec<u8> {
	let path = Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("testdata")
		.join(file);
	std::fs::read(&path).unwrap_or_else(|err| panic!("reading {path:?}: {err}"))
}

/// Renders the code points in `range` of the test font `file`, skipping those it lacks.
fn render(file: &str, range: RangeInclusive<u32>, sdf_step: u8) -> Vec<PbfGlyph> {
	let entry = FontFileEntry::new(testdata(file)).unwrap();
	let renderer = Renderer::new_precise().with_sdf_step(sdf_step).unwrap();
	range
		.filter_map(|codepoint| entry.render_glyph(&renderer, codepoint))
		.collect()
}

/// How many glyphs there are, and an FNV-1a hash of their metrics and bitmaps.
fn hash(glyphs: &[PbfGlyph]) -> (usize, String) {
	let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
	let mut feed = |bytes: &[u8]| {
		for &b in bytes {
			hash ^= b as u64;
			hash = hash.wrapping_mul(0x0100_0000_01b3);
		}
	};
	for g in glyphs {
		feed(&g.id.to_le_bytes());
		feed(&g.width.to_le_bytes());
		feed(&g.height.to_le_bytes());
		feed(&g.left.to_le_bytes());
		feed(&g.top.to_le_bytes());
		feed(&g.advance.to_le_bytes());
		feed(g.bitmap.as_deref().unwrap_or_default());
	}
	(glyphs.len(), format!("{hash:016x}"))
}

#[test]
fn test_synthesized_arabic_forms_are_unchanged() {
	// Every glyph is shaped from GSUB and GPOS, as the font maps no presentation form.
	let glyphs = render("Arabic Forms Test - Regular.ttf", 0xFE70..=0xFEFF, 1);
	assert_eq!(hash(&glyphs), (125, "deccced57612d3e8".into()));
}

#[test]
fn test_composite_glyphs_are_unchanged() {
	// Latin Extended Additional: Vietnamese and other letters built from components.
	let glyphs = render("Noto Sans/Noto Sans - Regular.ttf", 0x1E00..=0x1EFF, 1);
	assert_eq!(hash(&glyphs), (256, "b3409cf14c7d3682".into()));
}

#[test]
fn test_cjk_glyphs_are_unchanged() {
	let glyphs = render("Noto Sans/Noto Sans JP - Regular.ttf", 0x4E00..=0x4EFF, 4);
	assert_eq!(hash(&glyphs), (175, "a97dae5f7fd57ae7".into()));
}

#[test]
fn test_cff_glyphs_are_unchanged() {
	let glyphs = render("Cubic Test - Regular.otf", 0x20..=0x7E, 1);
	assert_eq!(hash(&glyphs), (95, "d4e1f73f61790b65".into()));
}

#[test]
fn test_cff_matches_truetype() {
	// The same design, once with cubic CFF outlines and once with quadratic glyf outlines,
	// must come out (almost) the same: same metrics, bitmaps at most a little apart.
	let cubic = render("Cubic Test - Regular.otf", 0x20..=0x7E, 1);
	let quadratic = render("Quadratic Test - Regular.ttf", 0x20..=0x7E, 1);
	assert_eq!(cubic.len(), 95);
	assert_eq!(quadratic.len(), 95);
	let mut worst = (0, 0.0);
	for (c, q) in cubic.iter().zip(&quadratic) {
		let id = c.id;
		assert_eq!(id, q.id);
		assert_eq!(c.advance, q.advance, "advance of U+{id:04X}");
		assert_eq!(
			(c.width, c.height),
			(q.width, q.height),
			"size of U+{id:04X}"
		);
		assert_eq!((c.left, c.top), (q.left, q.top), "position of U+{id:04X}");
		let (Some(cb), Some(qb)) = (&c.bitmap, &q.bitmap) else {
			assert_eq!(c.bitmap, q.bitmap, "U+{id:04X}");
			continue;
		};
		let mean = cb
			.iter()
			.zip(qb)
			.map(|(&a, &b)| (a as f64 - b as f64).abs())
			.sum::<f64>()
			/ cb.len() as f64;
		if mean > worst.1 {
			worst = (id, mean);
		}
	}
	// Curves are flattened differently, which moves a few SDF values by a step or two. At
	// 0.18 for U+0039 today, a regression in the CFF path would be far above this.
	assert!(
		worst.1 < 0.5,
		"U+{:04X} differs by {:.3} on average",
		worst.0,
		worst.1
	);
}

#[test]
fn test_coverage_and_glyphs_agree() {
	// Every code point a font covers has a glyph, and no other one has.
	for file in [
		"Fira Sans - Regular.ttf",
		"Cubic Test - Regular.otf",
		"Quadratic Test - Regular.ttf",
		"Arabic Forms Test - Regular.ttf",
		"Noto Sans/Noto Sans - Regular.ttf",
		"Noto Sans/Noto Sans Arabic - Regular.ttf",
	] {
		let entry = FontFileEntry::new(testdata(file)).unwrap();
		let data = testdata(file);
		let source = GlyphSource::new(&FontRef::new(&data).unwrap()).unwrap();
		let mapped = (0..0x11_0000)
			.filter(|&codepoint| source.glyph_id(codepoint).is_some())
			.collect::<Vec<u32>>();
		let mut covered = entry.metadata.codepoints.clone();
		covered.retain(|codepoint| !entry.synthesized.contains_key(codepoint));
		assert_eq!(mapped, covered, "{file}");
	}
}

/// A small deterministic random generator (xorshift), so the test is the same every run.
fn random(seed: &mut u64) -> u64 {
	*seed ^= *seed << 13;
	*seed ^= *seed >> 7;
	*seed ^= *seed << 17;
	*seed
}

#[test]
fn test_broken_fonts_do_not_panic() {
	// A panic would abort the whole WebAssembly module in a browser, so broken fonts must
	// fail with an error or render what they can. Truncated files and files with random
	// bytes changed exercise the parsers of all three outline paths: TrueType, CFF, and
	// shaping for the Arabic forms.
	let renderer = Renderer::new_precise();
	let try_font = |data: Vec<u8>| {
		if let Ok(entry) = FontFileEntry::new(data) {
			for codepoint in [0x20, 0x41, 0x61, 0x628, 0xFE92] {
				entry.render_glyph(&renderer, codepoint);
			}
		}
	};
	let mut seed = 0x1234_5678_9abc_def0;
	for file in [
		"Fira Sans - Regular.ttf",
		"Cubic Test - Regular.otf",
		"Arabic Forms Test - Regular.ttf",
	] {
		let font = testdata(file);
		for i in 1..20 {
			try_font(font[..font.len() * i / 20].to_vec());
		}
		for _ in 0..30 {
			let mut data = font.clone();
			for _ in 0..20 {
				let i = (random(&mut seed) % data.len() as u64) as usize;
				data[i] = random(&mut seed) as u8;
			}
			try_font(data);
		}
	}
}
