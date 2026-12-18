//! Lists the fonts a command renders: one line per font for a normal run, and every source
//! file for `--dry-run`.

use crate::font::FontWrapper;
use std::path::{Path, PathBuf};

/// One line per font with the number of its source files, e.g. `  noto_sans_regular: 23 files`,
/// after a heading line.
pub fn summary<'a>(fonts: impl IntoIterator<Item = (&'a str, &'a FontWrapper)>) -> String {
	let lines = fonts
		.into_iter()
		.map(|(name, font)| {
			let count = font.files.len();
			let files = if count == 1 { "file" } else { "files" };
			format!("  {name}: {count} {files}\n")
		})
		.collect::<Vec<_>>();
	format!("Fonts to render: {}\n{}", lines.len(), lines.concat())
}

/// Every font with its source files in order of precedence, each with the family, weight,
/// width and style read from it, in aligned columns under a heading line.
///
/// A path is shown relative to the first of `roots` that contains it. A root that is the
/// font file itself shows the file name.
pub fn details<'a>(
	fonts: impl IntoIterator<Item = (&'a str, &'a FontWrapper)>,
	roots: &[PathBuf],
) -> String {
	// Each font's name and the columns of its source files.
	let fonts = fonts
		.into_iter()
		.map(|(name, font)| {
			let rows = font
				.files
				.iter()
				.map(|file| {
					let meta = &file.metadata;
					[
						file
							.path
							.as_deref()
							.map_or("?".to_string(), |p| relative(p, roots)),
						meta.exact_family.clone(),
						meta.weight.to_string(),
						meta.width.clone(),
						meta.style.clone(),
					]
				})
				.collect::<Vec<_>>();
			(name, rows)
		})
		.collect::<Vec<_>>();

	// Pad all but the last column to the same width across all fonts. Paths are indented.
	let heading = ["FONT / FILE", "FAMILY", "WEIGHT", "WIDTH", "STYLE"].map(String::from);
	let mut widths = heading.clone().map(|h| h.chars().count());
	for (_, rows) in &fonts {
		for row in rows {
			widths[0] = widths[0].max(row[0].chars().count() + 2);
			for (width, cell) in widths.iter_mut().zip(row).skip(1) {
				*width = (*width).max(cell.chars().count());
			}
		}
	}
	let line = |cells: &[String; 5]| {
		let padded = cells
			.iter()
			.zip(widths)
			.map(|(cell, width)| format!("{cell:<width$}"))
			.collect::<Vec<_>>();
		format!("{}\n", padded.join("  ").trim_end())
	};

	let mut out = line(&heading);
	for (name, rows) in fonts {
		out.push_str(&format!("{name}\n"));
		for mut row in rows {
			row[0] = format!("  {}", row[0]);
			out.push_str(&line(&row));
		}
	}
	out
}

/// `path` relative to the first root that contains it, else the whole path.
fn relative(path: &Path, roots: &[PathBuf]) -> String {
	for root in roots {
		if let Ok(rest) = path.strip_prefix(root) {
			// The root is the font file itself.
			if rest.as_os_str().is_empty() {
				if let Some(name) = path.file_name() {
					return name.to_string_lossy().to_string();
				}
			}
			return rest.to_string_lossy().to_string();
		}
	}
	path.to_string_lossy().to_string()
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::font::FontFileEntry;

	fn testdata() -> PathBuf {
		PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata")
	}

	/// A font made of the given test files.
	fn font(files: &[&str]) -> FontWrapper {
		let mut font = FontWrapper::default();
		for file in files {
			font.add_file(FontFileEntry::from_path(&testdata().join(file)).unwrap());
		}
		font
	}

	#[test]
	fn test_summary() {
		let noto = font(&[
			"Noto Sans/Noto Sans - Regular.ttf",
			"Noto Sans/Noto Sans Arabic - Regular.ttf",
		]);
		let fira = font(&["Fira Sans - Regular.ttf"]);
		assert_eq!(
			summary([("fira_sans_regular", &fira), ("noto_sans_regular", &noto)]),
			"Fonts to render: 2\n  fira_sans_regular: 1 file\n  noto_sans_regular: 2 files\n"
		);
	}

	#[test]
	fn test_details() {
		let italic = font(&[
			"Noto Sans/Noto Sans - Italic.ttf",
			"Noto Sans/Noto Sans - Regular.ttf",
			"Noto Sans/Noto Sans Arabic - Regular.ttf",
		]);
		let fira = font(&["Fira Sans - Regular.ttf"]);
		let text = details(
			[
				("noto_sans_regular_italic", &italic),
				("fira_sans_regular", &fira),
			],
			&[testdata()],
		);
		assert_eq!(
			text,
			"\
FONT / FILE                                 FAMILY            WEIGHT  WIDTH   STYLE
noto_sans_regular_italic
  Noto Sans/Noto Sans - Italic.ttf          Noto Sans         400     normal  italic
  Noto Sans/Noto Sans - Regular.ttf         Noto Sans         400     normal  normal
  Noto Sans/Noto Sans Arabic - Regular.ttf  Noto Sans Arabic  400     normal  normal
fira_sans_regular
  Fira Sans - Regular.ttf                   Fira Sans         400     normal  normal
"
		);
	}

	#[test]
	fn test_relative() {
		let dir = testdata();
		let file = dir.join("Noto Sans/Noto Sans - Regular.ttf");
		assert_eq!(
			relative(&file, std::slice::from_ref(&dir)),
			"Noto Sans/Noto Sans - Regular.ttf"
		);
		// The second root is used if the first doesn't contain the path.
		assert_eq!(
			relative(&file, &[dir.join("other"), dir.join("Noto Sans")]),
			"Noto Sans - Regular.ttf"
		);
		// A root that is the file itself shows its name.
		assert_eq!(
			relative(&file, std::slice::from_ref(&file)),
			"Noto Sans - Regular.ttf"
		);
		// No root contains it: the whole path.
		assert_eq!(relative(&file, &[]), file.to_string_lossy());
	}
}
