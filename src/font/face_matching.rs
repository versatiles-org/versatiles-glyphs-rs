//! Picks the face of a fallback family that fits a face best, like CSS font matching.

use super::FontMetadata;

/// Returns the index of the face in `candidates` that fits `wanted` best, or `None` if
/// `candidates` is empty.
///
/// It follows the font matching of CSS Fonts Level 4 (§5.2), which a browser uses to pick a
/// face from a `font-family` fallback: width is matched first, then style, then weight.
/// If several faces fit equally well, the first one wins.
///
/// - **Width:** the same width, else for a normal or narrower width the next narrower one
///   and then the next wider one, and the other way round for a wider width.
/// - **Style:** the same style, else the other one. An italic face falls back to an
///   upright one.
/// - **Weight:** for 400 and 500, the same weight, then heavier up to 500, then lighter,
///   then heavier. Below 400, lighter first, then heavier. Above 500, heavier first,
///   then lighter.
pub fn closest_face(wanted: &FontMetadata, candidates: &[&FontMetadata]) -> Option<usize> {
	candidates
		.iter()
		.enumerate()
		.min_by_key(|(_, have)| {
			(
				width_rank(&wanted.width, &have.width),
				u16::from(wanted.style != have.style),
				weight_rank(wanted.weight, have.weight),
			)
		})
		.map(|(index, _)| index)
}

/// The width as a number, like `usWidthClass` in the OS/2 table: 5 is normal, smaller is
/// narrower. The widths are those that [`super::parse_font_name`] returns.
fn width_class(width: &str) -> u16 {
	match width {
		"extra-condensed" => 2,
		"condensed" => 3,
		"semi-condensed" => 4,
		_ => 5,
	}
}

/// How badly the width `have` fits `want`: 0 is a perfect fit, larger is worse.
fn width_rank(want: &str, have: &str) -> u16 {
	let (want, have) = (width_class(want), width_class(have));
	// The direction to search first: narrower for normal and narrower widths.
	let first_narrower = want <= 5;
	if (have <= want) == first_narrower || have == want {
		want.abs_diff(have)
	} else {
		100 + want.abs_diff(have)
	}
}

/// How badly the weight `have` fits `want`: 0 is a perfect fit, larger is worse.
fn weight_rank(want: u16, have: u16) -> u16 {
	let distance = want.abs_diff(have);
	if (400..=500).contains(&want) {
		if have >= want && have <= 500 {
			distance
		} else if have < want {
			1000 + distance
		} else {
			2000 + distance
		}
	} else if want < 400 {
		if have <= want {
			distance
		} else {
			1000 + distance
		}
	} else if have >= want {
		distance
	} else {
		1000 + distance
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn face(weight: u16, width: &str, style: &str) -> FontMetadata {
		FontMetadata {
			name: String::new(),
			family: String::new(),
			exact_family: String::new(),
			codepoints: Vec::new(),
			style: style.to_string(),
			weight,
			width: width.to_string(),
		}
	}

	/// Returns the face that `closest_face` picks, as `"{weight} {width} {style}"`.
	fn pick(wanted: &FontMetadata, candidates: &[FontMetadata]) -> String {
		let refs = candidates.iter().collect::<Vec<_>>();
		let found = &candidates[closest_face(wanted, &refs).unwrap()];
		format!("{} {} {}", found.weight, found.width, found.style)
	}

	#[test]
	fn test_no_candidates() {
		assert_eq!(closest_face(&face(400, "normal", "normal"), &[]), None);
	}

	#[test]
	fn test_italic_falls_back_to_upright() {
		// Noto Sans Arabic has no italic: the italic faces of Noto Sans use the upright ones.
		let arabic = [face(400, "normal", "normal"), face(700, "normal", "normal")];
		assert_eq!(
			pick(&face(400, "normal", "italic"), &arabic),
			"400 normal normal"
		);
		assert_eq!(
			pick(&face(700, "normal", "italic"), &arabic),
			"700 normal normal"
		);
	}

	#[test]
	fn test_style_wins_over_weight() {
		let faces = [face(400, "normal", "normal"), face(700, "normal", "italic")];
		assert_eq!(
			pick(&face(400, "normal", "italic"), &faces),
			"700 normal italic"
		);
	}

	#[test]
	fn test_width_wins_over_style() {
		let faces = [
			face(400, "normal", "italic"),
			face(400, "condensed", "normal"),
		];
		assert_eq!(
			pick(&face(400, "condensed", "italic"), &faces),
			"400 condensed normal"
		);
	}

	#[test]
	fn test_width_order() {
		let faces = [
			face(400, "extra-condensed", "normal"),
			face(400, "semi-condensed", "normal"),
			face(400, "normal", "normal"),
		];
		// Condensed looks narrower first.
		assert_eq!(
			pick(&face(400, "condensed", "normal"), &faces),
			"400 extra-condensed normal"
		);
		// Without a narrower face, it takes the next wider one.
		assert_eq!(
			pick(&face(400, "condensed", "normal"), &faces[1..]),
			"400 semi-condensed normal"
		);
	}

	#[test]
	fn test_weight_order() {
		let weights = |list: &[u16]| {
			list
				.iter()
				.map(|&w| face(w, "normal", "normal"))
				.collect::<Vec<_>>()
		};
		let pick_weight = |want: u16, list: &[u16]| {
			let found = pick(&face(want, "normal", "normal"), &weights(list));
			found.split(' ').next().unwrap().parse::<u16>().unwrap()
		};

		// 400 takes 500 before anything lighter, and lighter before heavier than 500.
		assert_eq!(pick_weight(400, &[300, 500, 700]), 500);
		assert_eq!(pick_weight(400, &[300, 700]), 300);
		assert_eq!(pick_weight(400, &[600, 700]), 600);
		// 500 takes 400 before lighter ones, and lighter before heavier.
		assert_eq!(pick_weight(500, &[300, 400, 600]), 400);
		assert_eq!(pick_weight(500, &[300, 600]), 300);
		// Light weights search lighter first.
		assert_eq!(pick_weight(300, &[200, 400]), 200);
		assert_eq!(pick_weight(300, &[400, 700]), 400);
		// Bold weights search heavier first.
		assert_eq!(pick_weight(600, &[500, 800]), 800);
		assert_eq!(pick_weight(600, &[400, 500]), 500);
		// Our usual case: a Medium face with Regular and Bold fallbacks takes Regular.
		assert_eq!(pick_weight(500, &[400, 700]), 400);
		// A SemiBold face takes Bold.
		assert_eq!(pick_weight(600, &[400, 700]), 700);
	}

	#[test]
	fn test_ties() {
		// For 400, 300 and 500 are equally far away, but CSS prefers 500.
		let faces = [face(300, "normal", "normal"), face(500, "normal", "normal")];
		assert_eq!(
			pick(&face(400, "normal", "normal"), &faces),
			"500 normal normal"
		);
		let same = [face(700, "normal", "normal"), face(700, "normal", "normal")];
		let refs = same.iter().collect::<Vec<_>>();
		assert_eq!(closest_face(&face(700, "normal", "normal"), &refs), Some(0));
	}
}
