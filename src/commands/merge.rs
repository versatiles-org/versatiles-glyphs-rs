use super::{font_list, render_args::RenderArgs};
use crate::font::{FontManager, FontWrapper};
use anyhow::Result;
use std::{
	io::Write,
	path::{self, PathBuf},
};

/// Merges one or more font files into a single font and writes its glyphs.
///
/// Use it when a font is split into several files, e.g. one per script (Arabic, Chinese, …).
/// All files become one font, whatever their names. If several files contain the same
/// character, the file listed first wins. The glyph ranges ({start}-{end}.pbf) are written
/// directly into the output, without a font directory, index.json or font_families.json.
///
/// Examples:
///   versatiles_glyphs merge -o glyphs/noto_sans_regular font.ttf
///   versatiles_glyphs merge -t font.ttf font_arabic.ttf font_chinese.ttf > glyphs.tar
#[derive(clap::Args, Debug)]
#[command(
	arg_required_else_help = true,
	disable_version_flag = true,
	verbatim_doc_comment
)]
pub struct Subcommand {
	/// One or more font files to merge and convert. Earlier files take precedence.
	#[arg(num_args=1..)]
	input_files: Vec<PathBuf>,

	#[command(flatten)]
	render: RenderArgs,
}

/// Executes the merge subcommand logic.
///
/// Loads all input files into a single [`FontWrapper`] and writes its glyph
/// blocks into the root of a directory or stdout tar.
pub fn run(args: &Subcommand, stdout: &mut (impl Write + Send + Sync + 'static)) -> Result<()> {
	// Canonicalize all input paths, keeping their order.
	let input_paths: Vec<PathBuf> = args
		.input_files
		.iter()
		.map(|p| Ok(path::absolute(p)?.canonicalize()?))
		.collect::<Result<Vec<_>>>()?;
	let font = FontWrapper::try_from(&input_paths[..])?;

	if args.render.dry_run {
		// The merged font has no ID, so it is listed under the name of its first file.
		let name = font.get_metadata()?.generate_name();
		let roots = [std::env::current_dir()?.canonicalize()?];
		write!(
			stdout,
			"{}",
			font_list::details([(name.as_str(), &font)], &roots)
		)?;
		return Ok(());
	}

	let mut writer = args.render.get_writer(stdout)?;
	let font_manager = FontManager::new(args.render.parallel());
	font_manager.render_font(&font, &mut writer, &args.render.get_renderer()?)?;
	writer.finish()?;

	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::protobuf::{PbfGlyph, PbfGlyphs};
	use prost::Message;
	use std::fs;

	fn testdata(name: &str) -> PathBuf {
		PathBuf::from(env!("CARGO_MANIFEST_DIR"))
			.join("testdata")
			.join(name)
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
	fn test_run_dry_run() -> Result<()> {
		let args = Subcommand {
			input_files: vec![
				testdata("Fira Sans - Regular.ttf"),
				testdata("Noto Sans/Noto Sans Arabic - Regular.ttf"),
			],
			render: RenderArgs {
				dry_run: true,
				..Default::default()
			},
		};
		let mut stdout = Vec::<u8>::new();
		run(&args, &mut stdout)?;

		// The font is listed under the name of its first file, with paths relative to the
		// current directory, which is the crate root in tests.
		let text = String::from_utf8(stdout)?;
		let lines = text.lines().map(str::trim_end).collect::<Vec<_>>();
		assert_eq!(
			lines,
			[
				"FONT / FILE                                          FAMILY            WEIGHT  WIDTH   STYLE",
				"Fira Sans Regular",
				"  testdata/Fira Sans - Regular.ttf                   Fira Sans         400     normal  normal",
				"  testdata/Noto Sans/Noto Sans Arabic - Regular.ttf  Noto Sans Arabic  400     normal  normal",
			]
		);
		Ok(())
	}

	#[test]
	fn test_run_with_file_output() -> Result<()> {
		let temp = tempfile::tempdir()?;
		let out = temp.path().join("glyphs");
		let args = Subcommand {
			input_files: vec![testdata("Fira Sans - Regular.ttf")],
			render: RenderArgs {
				output_directory: Some(out.to_str().unwrap().to_string()),
				dummy: true,
				..Default::default()
			},
		};

		run(&args, &mut Vec::<u8>::new())?;

		// Exactly one `.pbf` per BMP range directly in the output directory, nothing else.
		let mut names = fs::read_dir(&out)?
			.map(|e| e.unwrap().file_name().into_string().unwrap())
			.collect::<Vec<_>>();
		names.sort_unstable();
		assert_eq!(names.len(), 256);
		assert!(names.iter().all(|n| n.ends_with(".pbf")));
		assert!(out.join("0-255.pbf").is_file());
		assert!(out.join("65280-65535.pbf").is_file());
		Ok(())
	}

	#[test]
	fn test_run_with_tar_to_stdout() -> Result<()> {
		let args = Subcommand {
			input_files: vec![testdata("Fira Sans - Regular.ttf")],
			render: RenderArgs {
				tar: true,
				dummy: true,
				..Default::default()
			},
		};

		let mut stdout = Vec::<u8>::new();
		run(&args, &mut stdout)?;

		assert_eq!(
			get_tar_entries(&stdout),
			[
				"\"0-255.pbf\": 80022",
				"\"1024-1279.pbf\": 118037",
				"\"11264-11519.pbf\": 3579",
				"\"1280-1535.pbf\": 26296",
				"\"256-511.pbf\": 130750",
				"\"3584-3839.pbf\": 592",
				"\"42752-43007.pbf\": 5761",
				"\"43776-44031.pbf\": 487",
				"\"512-767.pbf\": 92634",
				"\"64256-64511.pbf\": 1032",
				"\"65024-65279.pbf\": 50",
				"\"7424-7679.pbf\": 7260",
				"\"768-1023.pbf\": 63760",
				"\"7680-7935.pbf\": 87078",
				"\"7936-8191.pbf\": 124520",
				"\"8192-8447.pbf\": 20301",
				"\"8448-8703.pbf\": 17395",
				"\"8704-8959.pbf\": 6511",
				"\"8960-9215.pbf\": 4375",
				"\"9472-9727.pbf\": 853"
			]
		);

		// 256 ranges and nothing else: no directory entries, no JSON files.
		let count = tar::Archive::new(&stdout[..]).entries()?.count();
		assert_eq!(count, 256);
		Ok(())
	}

	#[test]
	fn test_run_merges_different_families_into_one_font() -> Result<()> {
		let temp = tempfile::tempdir()?;
		let render = |name: &str, input_files: Vec<PathBuf>| -> Result<PathBuf> {
			let out = temp.path().join(name);
			let args = Subcommand {
				input_files,
				render: RenderArgs {
					output_directory: Some(out.to_str().unwrap().to_string()),
					dummy: true,
					..Default::default()
				},
			};
			run(&args, &mut Vec::<u8>::new())?;
			Ok(out)
		};

		// Different families (Fira Sans, Noto Sans Arabic) still end up in a single font.
		let fira = testdata("Fira Sans - Regular.ttf");
		let arabic = testdata("Noto Sans/Noto Sans Arabic - Regular.ttf");
		let merged = render("merged", vec![fira.clone(), arabic.clone()])?;
		let fira_only = render("fira", vec![fira])?;
		let arabic_only = render("arabic", vec![arabic])?;

		assert_eq!(fs::read_dir(&merged)?.count(), 256);
		// Arabic glyphs come from the Arabic font …
		assert_eq!(
			fs::read(merged.join("1536-1791.pbf"))?,
			fs::read(arabic_only.join("1536-1791.pbf"))?
		);
		// … and where both fonts have a glyph, it comes from Fira Sans, the first file.
		let decode = |path: PathBuf| -> Result<Vec<PbfGlyph>> {
			Ok(PbfGlyphs::decode(fs::read(path)?.as_slice())?.into_glyphs())
		};
		let merged_latin = decode(merged.join("0-255.pbf"))?;
		let fira_latin = decode(fira_only.join("0-255.pbf"))?;
		let arabic_latin = decode(arabic_only.join("0-255.pbf"))?;
		assert!(merged_latin.len() > fira_latin.len());
		for glyph in &fira_latin {
			assert!(
				merged_latin.contains(glyph),
				"U+{:04X} not from Fira",
				glyph.id
			);
		}
		// The glyphs Fira lacks are filled in from the Arabic font.
		for glyph in &merged_latin {
			assert!(fira_latin.contains(glyph) || arabic_latin.contains(glyph));
		}
		Ok(())
	}
}
