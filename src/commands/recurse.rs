use super::{font_list, render_args::RenderArgs};
use crate::font::{closest_face, FontManager, FontMetadata};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use skrifa::FontRef;
use std::{
	fs,
	io::Write,
	path::{self, Path, PathBuf},
};

/// Scans directories for .ttf and .otf files and converts each font into a glyph set.
///
/// Files are grouped into fonts by the names inside them, so a font split into several files
/// (e.g. one per script) becomes one glyph set. Writes one directory per font, plus index.json
/// and font_families.json.
///
/// If a directory contains a fonts.json, its fonts are used instead of the files found there.
/// It is a list, and each entry is one of two kinds:
///   - { name: string, sources: string[] }: one font, made of the files listed.
///       - name: the name of the font, like "Noto Sans Regular".
///       - sources: the font files to merge, relative to the directory. Earlier files win.
///   - { family: string, fallbacks: string[] }: every face of a family in the directory.
///       - family: the family, like "Noto Sans". Each of its files becomes a font.
///         An italic font falls back to the closest upright face of the family first.
///       - fallbacks: families that fill in the characters the family lacks, like
///         "Noto Sans Arabic". Each font gets the face of each fallback family that fits it
///         best, as in CSS: the same width, then the same style, then the nearest weight.
///         An italic face without an italic fallback gets the upright one.
///
/// Families are named as in the font files, without weight and width words.
///
/// Examples:
///   versatiles_glyphs recurse -o glyphs fonts/
///   versatiles_glyphs recurse -t fonts/ | gzip -9 > glyphs.tar.gz
#[derive(clap::Args, Debug)]
#[command(arg_required_else_help = true, verbatim_doc_comment)]
pub struct Subcommand {
	/// Directories to scan for font files.
	#[arg(num_args=1..)]
	input_directories: Vec<PathBuf>,

	#[command(flatten)]
	render: RenderArgs,

	/// Skip writing the `font_families.json` file.
	#[arg(long)]
	no_families: bool,

	/// Skip writing the `index.json` file.
	#[arg(long)]
	no_index: bool,

	/// Write ranges that are identical to an already written range as hardlinks.
	///
	/// This happens when several fonts share the same fallback files (e.g. an italic face
	/// that falls back to upright CJK fonts). Such ranges are rendered only once, which
	/// saves time and space. With `--tar`, the consumer must support hardlink entries.
	#[arg(long)]
	link_duplicates: bool,
}

/// One entry of a `fonts.json`.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum FontConfig {
	/// One font, made of the files listed.
	Font(FontSources),
	/// Every face of a family, each with the closest faces of its fallback families.
	Family(FamilyFallbacks),
}

/// A font made of the files listed.
#[derive(Debug, Deserialize)]
struct FontSources {
	/// Descriptive name for the font or set of merged fonts.
	name: String,
	/// Paths to `.ttf` / `.otf` files, relative to the containing folder.
	sources: Vec<String>,
}

/// A family whose faces are found in the directory, completed by fallback families.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FamilyFallbacks {
	/// The family whose faces become fonts, as in [`FontMetadata::exact_family`].
	family: String,
	/// Families to take the characters from that `family` lacks, in order of precedence.
	#[serde(default)]
	fallbacks: Vec<String>,
}

/// Executes the recurse subcommand logic.
///
/// Scans specified directories, reading `fonts.json` if present, and
/// merges fonts into a [`FontManager`]. The glyph data is written
/// either to a directory or stdout tar.
///
/// With `--dry-run`, it prints the fonts and their source files to `stdout` instead and
/// stops. Otherwise it prints one line per font to stderr before rendering.
pub fn run(args: &Subcommand, stdout: &mut (impl Write + Send + Sync + 'static)) -> Result<()> {
	let mut font_manager = FontManager::new(args.render.parallel());
	font_manager.link_duplicates = args.link_duplicates;

	let mut roots = Vec::new();
	for dir in &args.input_directories {
		let canonical = path::absolute(dir)?.canonicalize()?;
		eprintln!("Scanning directory: {canonical:?}");
		scan(&canonical, &mut font_manager)?;
		roots.push(canonical);
	}

	let fonts = || {
		font_manager
			.fonts
			.iter()
			.map(|(id, font)| (id.as_str(), font))
	};
	if args.render.dry_run {
		write!(stdout, "{}", font_list::details(fonts(), &roots))?;
		return Ok(());
	}
	eprint!("{}", font_list::summary(fonts()));

	let mut writer = args.render.get_writer(stdout)?;
	font_manager.render_glyphs(&mut writer, &args.render.get_renderer()?)?;
	if !args.no_index {
		font_manager.write_index_json(&mut writer)?;
	}
	if !args.no_families {
		font_manager.write_families_json(&mut writer)?;
	}

	writer.finish()?;

	Ok(())
}

/// Recursively scans directories and adds matching font files to the [`FontManager`].
fn scan(path: &Path, font_manager: &mut FontManager) -> Result<()> {
	if path.is_file() {
		let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
		if extension == "ttf" || extension == "otf" {
			font_manager.add_path(path)?;
		}
	} else if path.is_dir() {
		let font_file = path.join("fonts.json");
		if font_file.exists() {
			let data =
				fs::read(&font_file).with_context(|| format!("Failed to read {font_file:?}"))?;
			let configs = serde_json::from_slice::<Vec<FontConfig>>(&data)
				.with_context(|| format!("Failed to parse {font_file:?}"))?;

			// The faces in the directory, read only if a family entry needs them.
			let mut faces: Option<Vec<(PathBuf, FontMetadata)>> = None;
			for config in configs {
				match config {
					FontConfig::Font(c) => font_manager.add_font_with_name(
						&c.name,
						&c.sources
							.iter()
							.map(|src| path.join(src))
							.collect::<Vec<_>>(),
					)?,
					FontConfig::Family(c) => {
						if faces.is_none() {
							faces = Some(read_faces(path)?);
						}
						add_family(&c, faces.as_deref().unwrap_or_default(), font_manager).with_context(
							|| format!("Failed to add the family {:?} of {font_file:?}", c.family),
						)?;
					}
				}
			}
		} else {
			for entry in sorted_entries(path)? {
				scan(&entry, font_manager)?;
			}
		}
	}
	Ok(())
}

/// The entries of a directory, sorted.
///
/// `read_dir` order is filesystem-dependent. Sort it, because the first file
/// added to a font wins when several files provide the same codepoint.
fn sorted_entries(dir: &Path) -> Result<Vec<PathBuf>> {
	let mut entries = fs::read_dir(dir)?
		.map(|entry| Ok(entry?.path()))
		.collect::<Result<Vec<_>>>()?;
	entries.sort_unstable();
	Ok(entries)
}

/// Reads the metadata of every font file directly in `dir`, sorted by path.
fn read_faces(dir: &Path) -> Result<Vec<(PathBuf, FontMetadata)>> {
	let mut faces = Vec::new();
	for path in sorted_entries(dir)? {
		let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
		if !path.is_file() || (extension != "ttf" && extension != "otf") {
			continue;
		}
		let data = fs::read(&path).with_context(|| format!("Failed to read {path:?}"))?;
		let font =
			FontRef::from_index(&data, 0).with_context(|| format!("Failed to parse {path:?}"))?;
		faces.push((path, FontMetadata::try_from(&font)?));
	}
	Ok(faces)
}

/// Adds one font for every face of `config.family` in `faces`. Its sources are the face
/// itself, for an italic face the closest upright face of the family, and then the closest
/// face (see [`closest_face`]) of each fallback family.
///
/// # Errors
///
/// Returns an error if a family has no faces, or if two faces of the family get the same name.
fn add_family(
	config: &FamilyFallbacks,
	faces: &[(PathBuf, FontMetadata)],
	font_manager: &mut FontManager,
) -> Result<()> {
	// The faces of a family, as paths and metadata.
	let family_faces = |family: &str| -> Result<(Vec<&PathBuf>, Vec<&FontMetadata>)> {
		let found = faces
			.iter()
			.filter(|(_, meta)| meta.exact_family == family)
			.map(|(path, meta)| (path, meta))
			.unzip::<_, _, Vec<_>, Vec<_>>();
		if found.0.is_empty() {
			let mut known = faces
				.iter()
				.map(|(_, meta)| meta.exact_family.as_str())
				.collect::<Vec<_>>();
			known.sort_unstable();
			known.dedup();
			bail!(
				"no font of the family {family:?} found, only of: {}",
				known.join(", ")
			);
		}
		Ok(found)
	};

	let (paths, metas) = family_faces(&config.family)?;
	let fallbacks = config
		.fallbacks
		.iter()
		.map(|family| family_faces(family))
		.collect::<Result<Vec<_>>>()?;

	// The upright faces of the family, the first fallback of its italic faces.
	let (upright_paths, upright_metas): (Vec<&PathBuf>, Vec<&FontMetadata>) = paths
		.iter()
		.zip(&metas)
		.filter(|(_, meta)| meta.style == "normal")
		.map(|(path, meta)| (*path, *meta))
		.unzip();

	let mut names = Vec::<String>::new();
	for (path, meta) in paths.iter().zip(&metas) {
		let name = meta.generate_name();
		if names.contains(&name) {
			bail!("two files of the family make the font {name:?}, the second is {path:?}");
		}

		let mut sources = vec![(*path).clone()];
		if meta.style != "normal" {
			if let Some(index) = closest_face(meta, &upright_metas) {
				sources.push(upright_paths[index].clone());
			}
		}
		for (fallback_paths, fallback_metas) in &fallbacks {
			// `family_faces` never returns an empty list, so there is always a closest face.
			if let Some(index) = closest_face(meta, fallback_metas) {
				sources.push(fallback_paths[index].clone());
			}
		}
		font_manager.add_font_with_name(&name, &sources)?;
		names.push(name);
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::font::FontWrapper;

	fn get_names(font: &FontWrapper) -> Vec<String> {
		let mut names = font
			.files
			.iter()
			.map(|f| f.metadata.name.clone())
			.collect::<Vec<_>>();
		names.sort_unstable();
		names
	}

	#[test]
	fn test_scan() -> Result<()> {
		let dir_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata");
		let mut font_manager = FontManager::new(false);
		scan(&dir_path, &mut font_manager)?;

		let mut keys = font_manager.fonts.keys().collect::<Vec<_>>();
		keys.sort_unstable();
		assert_eq!(
			keys,
			[
				"cubic_test_regular",
				"fira_sans_regular",
				"forms_test_regular",
				"noto_sans_regular",
				"noto_sans_regular_italic",
				"quadratic_test_regular"
			]
		);

		// Without a fonts.json, the italic face gets no upright or script fallbacks.
		assert_eq!(
			get_names(font_manager.fonts.get("noto_sans_regular_italic").unwrap()),
			["Noto Sans"]
		);

		assert_eq!(
			get_names(font_manager.fonts.get("noto_sans_regular").unwrap()),
			[
				"Noto Sans",
				"Noto Sans Arabic",
				"Noto Sans Armenian",
				"Noto Sans Balinese",
				"Noto Sans Bengali",
				"Noto Sans Devanagari",
				"Noto Sans Ethiopic",
				"Noto Sans Georgian",
				"Noto Sans Gujarati",
				"Noto Sans Gurmukhi",
				"Noto Sans Hebrew",
				"Noto Sans JP",
				"Noto Sans Javanese",
				"Noto Sans KR",
				"Noto Sans Kannada",
				"Noto Sans Khmer",
				"Noto Sans Lao",
				"Noto Sans Myanmar",
				"Noto Sans Oriya",
				"Noto Sans SC",
				"Noto Sans Sinhala",
				"Noto Sans Tamil",
				"Noto Sans Thai"
			]
		);

		assert_eq!(
			get_names(font_manager.fonts.get("fira_sans_regular").unwrap()),
			["Fira Sans"]
		);

		Ok(())
	}

	fn get_tar_entries(data: &[u8]) -> Vec<String> {
		let mut tar = tar::Archive::new(data);
		let mut entries = tar
			.entries()
			.unwrap()
			.filter_map(|e| {
				let mut e = e.unwrap();
				let mut data = Vec::new();
				std::io::Read::read_to_end(&mut e, &mut data).unwrap();
				// Skip the ranges without glyphs, a font stack with only its range.
				let path = e.path().unwrap().into_owned();
				if path.extension().is_some_and(|x| x == "pbf")
					&& <crate::protobuf::PbfGlyphs as prost::Message>::decode(&data[..])
						.unwrap()
						.into_glyphs()
						.is_empty()
				{
					return None;
				}
				Some(format!("{path:?}: {}", e.size()))
			})
			.collect::<Vec<_>>();
		entries.sort_unstable();
		entries
	}

	#[test]
	fn test_run_with_file_output() -> Result<()> {
		let temp = tempfile::tempdir()?;
		let out = temp.path().join("glyphs");
		let args = Subcommand {
			input_directories: vec![
				PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/Fira Sans - Regular.ttf")
			],
			render: RenderArgs {
				output_directory: Some(out.to_str().unwrap().to_string()),
				dummy: true,
				..Default::default()
			},
			no_families: false,
			no_index: false,
			link_duplicates: false,
		};

		let mut stdout = Vec::<u8>::new();
		run(&args, &mut stdout)?;

		// Files were laid out per the frontend spec.
		assert!(out.is_dir());
		assert!(out.join("fira_sans_regular").is_dir());
		assert!(out.join("fira_sans_regular/0-255.pbf").is_file());
		assert!(out.join("font_families.json").is_file());
		assert!(out.join("index.json").is_file());

		let index = std::fs::read_to_string(out.join("index.json"))?;
		assert!(index.contains("fira_sans_regular"));
		Ok(())
	}

	#[test]
	fn test_run_with_no_families_and_no_index_flags() -> Result<()> {
		let temp = tempfile::tempdir()?;
		let out = temp.path().join("glyphs");
		let args = Subcommand {
			input_directories: vec![
				PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/Fira Sans - Regular.ttf")
			],
			render: RenderArgs {
				output_directory: Some(out.to_str().unwrap().to_string()),
				dummy: true,
				..Default::default()
			},
			no_families: true,
			no_index: true,
			link_duplicates: false,
		};

		let mut stdout = Vec::<u8>::new();
		run(&args, &mut stdout)?;

		// Glyphs rendered, but the two metadata JSON files were skipped.
		assert!(out.join("fira_sans_regular/0-255.pbf").is_file());
		assert!(!out.join("font_families.json").exists());
		assert!(!out.join("index.json").exists());
		Ok(())
	}

	#[test]
	fn test_run_with_fonts_json_manifest() -> Result<()> {
		let temp = tempfile::tempdir()?;

		// Build a directory containing a font and a fonts.json that points at it.
		let font_dir = temp.path().join("input");
		std::fs::create_dir(&font_dir)?;
		std::fs::copy(
			PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/Fira Sans - Regular.ttf"),
			font_dir.join("font.ttf"),
		)?;
		std::fs::write(
			font_dir.join("fonts.json"),
			r#"[{"name": "Custom Merged Sans", "sources": ["font.ttf"]}]"#,
		)?;

		let out = temp.path().join("glyphs");
		let args = Subcommand {
			input_directories: vec![font_dir],
			render: RenderArgs {
				output_directory: Some(out.to_str().unwrap().to_string()),
				dummy: true,
				..Default::default()
			},
			no_families: false,
			no_index: false,
			link_duplicates: false,
		};

		let mut stdout = Vec::<u8>::new();
		run(&args, &mut stdout)?;

		// `name_to_id` lower-cases and underscore-joins the manifest name.
		assert!(out.join("custom_merged_sans").is_dir());
		assert!(out.join("custom_merged_sans/0-255.pbf").is_file());
		Ok(())
	}

	/// A directory with Noto Sans (upright and italic), two of its script fonts, Fira Sans
	/// and the given fonts.json.
	fn family_dir(fonts_json: &str) -> Result<tempfile::TempDir> {
		let temp = tempfile::tempdir()?;
		let testdata = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata");
		for file in [
			"Noto Sans/Noto Sans - Italic.ttf",
			"Noto Sans/Noto Sans - Regular.ttf",
			"Noto Sans/Noto Sans Arabic - Regular.ttf",
			"Noto Sans/Noto Sans Tamil - Regular.ttf",
			"Fira Sans - Regular.ttf",
		] {
			let name = Path::new(file).file_name().unwrap();
			std::fs::copy(testdata.join(file), temp.path().join(name))?;
		}
		std::fs::write(temp.path().join("fonts.json"), fonts_json)?;
		Ok(temp)
	}

	#[test]
	fn test_run_dry_run() -> Result<()> {
		let temp = family_dir(r#"[{"family": "Noto Sans", "fallbacks": ["Noto Sans Arabic"]}]"#)?;

		// An existing output directory, which `--force` would replace in a real run.
		let out = tempfile::tempdir()?;
		std::fs::write(out.path().join("notes.txt"), "keep")?;

		let args = Subcommand {
			input_directories: vec![temp.path().to_path_buf()],
			render: RenderArgs {
				output_directory: Some(out.path().to_str().unwrap().to_string()),
				force: true,
				dry_run: true,
				dummy: true,
				..Default::default()
			},
			no_families: false,
			no_index: false,
			link_duplicates: false,
		};
		let mut stdout = Vec::<u8>::new();
		run(&args, &mut stdout)?;

		let text = String::from_utf8(stdout)?;
		let lines = text.lines().map(str::trim_end).collect::<Vec<_>>();
		assert_eq!(
			lines,
			[
				"FONT / FILE                       FAMILY            WEIGHT  WIDTH   STYLE",
				"noto_sans_regular",
				"  Noto Sans - Regular.ttf         Noto Sans         400     normal  normal",
				"  Noto Sans Arabic - Regular.ttf  Noto Sans Arabic  400     normal  normal",
				"noto_sans_regular_italic",
				"  Noto Sans - Italic.ttf          Noto Sans         400     normal  italic",
				"  Noto Sans - Regular.ttf         Noto Sans         400     normal  normal",
				"  Noto Sans Arabic - Regular.ttf  Noto Sans Arabic  400     normal  normal",
			]
		);

		// Nothing was written or deleted.
		let entries = std::fs::read_dir(out.path())?.count();
		assert_eq!(entries, 1);
		assert!(out.path().join("notes.txt").is_file());
		Ok(())
	}

	#[test]
	fn test_scan_family_with_fallbacks() -> Result<()> {
		let temp = family_dir(
			r#"[{"family": "Noto Sans", "fallbacks": ["Noto Sans Tamil", "Noto Sans Arabic"]}]"#,
		)?;
		let mut manager = FontManager::new(false);
		scan(temp.path(), &mut manager)?;

		// Only the faces of the family become fonts, not the fallbacks or Fira Sans.
		assert_eq!(
			manager.fonts.keys().collect::<Vec<_>>(),
			["noto_sans_regular", "noto_sans_regular_italic"]
		);

		// The sources of a font, as "{exact family} {style}".
		let sources = |id: &str| {
			manager.fonts[id]
				.files
				.iter()
				.map(|f| format!("{} {}", f.metadata.exact_family, f.metadata.style))
				.collect::<Vec<_>>()
		};
		// The face comes first, then the fallbacks in the order of the config.
		assert_eq!(
			sources("noto_sans_regular"),
			[
				"Noto Sans normal",
				"Noto Sans Tamil normal",
				"Noto Sans Arabic normal"
			]
		);
		// The italic face falls back to the upright face of its family first, and to the
		// upright faces of the fallback families, which have no italic.
		assert_eq!(
			sources("noto_sans_regular_italic"),
			[
				"Noto Sans italic",
				"Noto Sans normal",
				"Noto Sans Tamil normal",
				"Noto Sans Arabic normal"
			]
		);
		Ok(())
	}

	#[test]
	fn test_scan_family_italic_renders_upright_fallback() -> Result<()> {
		let temp = family_dir(r#"[{"family": "Noto Sans"}]"#)?;
		let mut manager = FontManager::new(false);
		scan(temp.path(), &mut manager)?;

		// A codepoint the italic file lacks comes from the upright file, not from nowhere.
		let italic = &manager.fonts["noto_sans_regular_italic"];
		let (italic_file, upright_file) = (&italic.files[0], &italic.files[1]);
		let missing = upright_file
			.metadata
			.codepoints
			.iter()
			.find(|cp| !italic_file.metadata.codepoints.contains(cp))
			.copied()
			.expect("the upright file has a codepoint the italic file lacks");
		assert!(
			italic.get_codepoints().contains(&missing),
			"U+{missing:04X}"
		);
		Ok(())
	}

	#[test]
	fn test_scan_family_and_font_entries() -> Result<()> {
		let temp = family_dir(
			r#"[
				{"family": "Fira Sans"},
				{"name": "Merged", "sources": ["Noto Sans - Regular.ttf", "Fira Sans - Regular.ttf"]}
			]"#,
		)?;
		let mut manager = FontManager::new(false);
		scan(temp.path(), &mut manager)?;
		assert_eq!(
			manager.fonts.keys().collect::<Vec<_>>(),
			["fira_sans_regular", "merged"]
		);
		assert_eq!(manager.fonts["fira_sans_regular"].files.len(), 1);
		Ok(())
	}

	#[test]
	fn test_scan_family_errors() -> Result<()> {
		let error = |fonts_json: &str| -> Result<String> {
			let temp = family_dir(fonts_json)?;
			let err = scan(temp.path(), &mut FontManager::new(false)).unwrap_err();
			Ok(format!("{err:#}"))
		};

		// An unknown family names the families that are there.
		let err = error(r#"[{"family": "Noto Sans", "fallbacks": ["Noto Sans Math"]}]"#)?;
		assert!(
			err.contains(r#"no font of the family "Noto Sans Math" found"#),
			"{err}"
		);
		assert!(
			err.contains("only of: Fira Sans, Noto Sans, Noto Sans Arabic, Noto Sans Tamil"),
			"{err}"
		);

		// The family is named as in the font, with its script.
		let err = error(r#"[{"family": "Noto Sans Arab"}]"#)?;
		assert!(
			err.contains(r#"no font of the family "Noto Sans Arab" found"#),
			"{err}"
		);

		// A misspelled key is an error, not an empty list of fallbacks.
		let err = error(r#"[{"family": "Noto Sans", "fallback": ["Noto Sans Arabic"]}]"#)?;
		assert!(err.contains("Failed to parse"), "{err}");
		Ok(())
	}

	#[test]
	fn test_run_with_link_duplicates() -> Result<()> {
		let temp = tempfile::tempdir()?;

		// Two faces sharing the Arabic font as fallback.
		let font_dir = temp.path().join("input");
		std::fs::create_dir(&font_dir)?;
		let testdata = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata");
		std::fs::copy(
			testdata.join("Noto Sans/Noto Sans Arabic - Regular.ttf"),
			font_dir.join("arabic.ttf"),
		)?;
		std::fs::copy(
			testdata.join("Noto Sans/Noto Sans - Regular.ttf"),
			font_dir.join("upright.ttf"),
		)?;
		std::fs::copy(
			testdata.join("Fira Sans - Regular.ttf"),
			font_dir.join("other.ttf"),
		)?;
		std::fs::write(
			font_dir.join("fonts.json"),
			r#"[
				{"name": "Face A", "sources": ["upright.ttf", "arabic.ttf"]},
				{"name": "Face B", "sources": ["other.ttf", "arabic.ttf"]}
			]"#,
		)?;

		let out = temp.path().join("glyphs");
		let args = Subcommand {
			input_directories: vec![font_dir],
			render: RenderArgs {
				output_directory: Some(out.to_str().unwrap().to_string()),
				dummy: true,
				..Default::default()
			},
			no_families: false,
			no_index: false,
			link_duplicates: true,
		};
		run(&args, &mut Vec::<u8>::new())?;

		let a = out.join("face_a/1536-1791.pbf");
		let b = out.join("face_b/1536-1791.pbf");
		assert_eq!(std::fs::read(&a)?, std::fs::read(&b)?);

		#[cfg(unix)]
		{
			use std::os::unix::fs::MetadataExt;
			// Linked: both paths point to the same inode.
			assert_eq!(std::fs::metadata(&a)?.ino(), std::fs::metadata(&b)?.ino());
			// Not linked: ranges with glyphs from different fonts.
			let a0 = std::fs::metadata(out.join("face_a/0-255.pbf"))?;
			let b0 = std::fs::metadata(out.join("face_b/0-255.pbf"))?;
			assert_ne!(a0.ino(), b0.ino());
		}
		Ok(())
	}

	#[test]
	fn test_scan_adds_files_in_sorted_order() -> Result<()> {
		// Both files map to `noto_sans_regular`; the first one added wins overlapping
		// codepoints, so the order must not depend on the filesystem.
		let temp = tempfile::tempdir()?;
		let noto = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/Noto Sans");
		std::fs::copy(
			noto.join("Noto Sans Arabic - Regular.ttf"),
			temp.path().join("b.ttf"),
		)?;
		std::fs::copy(
			noto.join("Noto Sans - Regular.ttf"),
			temp.path().join("a.ttf"),
		)?;

		let mut manager = FontManager::new(false);
		scan(temp.path(), &mut manager)?;

		let names = manager.fonts["noto_sans_regular"]
			.files
			.iter()
			.map(|f| f.metadata.name.as_str())
			.collect::<Vec<_>>();
		assert_eq!(names, ["Noto Sans", "Noto Sans Arabic"]);
		Ok(())
	}

	#[test]
	fn test_scan_skips_non_font_files() -> Result<()> {
		let temp = tempfile::tempdir()?;
		std::fs::write(temp.path().join("README.txt"), b"this is not a font")?;
		std::fs::copy(
			PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/Fira Sans - Regular.ttf"),
			temp.path().join("font.ttf"),
		)?;

		let mut manager = FontManager::new(false);
		scan(temp.path(), &mut manager)?;
		// Only the .ttf file was added; README.txt was skipped.
		assert_eq!(manager.fonts.len(), 1);
		Ok(())
	}

	#[test]
	fn test_run_with_tar_to_stdout() -> Result<()> {
		// Pretend we have multiple directories, but they actually reference the same testdata dir.
		let args = Subcommand {
			input_directories: vec![
				PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/Fira Sans - Regular.ttf")
			],
			render: RenderArgs {
				tar: true,
				dummy: true,
				..Default::default()
			},
			no_families: false,
			no_index: false,
			link_duplicates: false,
		};

		let mut stdout = Vec::<u8>::new();
		run(&args, &mut stdout)?;

		assert_eq!(
			get_tar_entries(&stdout),
			[
				"\"fira_sans_regular/\": 0",
				"\"fira_sans_regular/0-255.pbf\": 80022",
				"\"fira_sans_regular/1024-1279.pbf\": 118037",
				"\"fira_sans_regular/11264-11519.pbf\": 3579",
				"\"fira_sans_regular/1280-1535.pbf\": 26296",
				"\"fira_sans_regular/256-511.pbf\": 130750",
				"\"fira_sans_regular/3584-3839.pbf\": 592",
				"\"fira_sans_regular/42752-43007.pbf\": 5761",
				"\"fira_sans_regular/43776-44031.pbf\": 487",
				"\"fira_sans_regular/512-767.pbf\": 92634",
				"\"fira_sans_regular/64256-64511.pbf\": 1032",
				"\"fira_sans_regular/65024-65279.pbf\": 50",
				"\"fira_sans_regular/7424-7679.pbf\": 7260",
				"\"fira_sans_regular/768-1023.pbf\": 63760",
				"\"fira_sans_regular/7680-7935.pbf\": 87078",
				"\"fira_sans_regular/7936-8191.pbf\": 124520",
				"\"fira_sans_regular/8192-8447.pbf\": 20301",
				"\"fira_sans_regular/8448-8703.pbf\": 17395",
				"\"fira_sans_regular/8704-8959.pbf\": 6511",
				"\"fira_sans_regular/8960-9215.pbf\": 4375",
				"\"fira_sans_regular/9472-9727.pbf\": 853",
				"\"font_families.json\": 365",
				"\"index.json\": 25"
			]
		);

		Ok(())
	}
}
