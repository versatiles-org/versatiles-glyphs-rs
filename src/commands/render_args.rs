use crate::{
	render::{Renderer, MAX_SDF_STEP},
	utils::prepare_output_directory,
	writer::Writer,
};
use anyhow::{bail, Result};
use std::{io::Write, path};

/// Output and rendering arguments shared by the `merge` and `recurse` subcommands.
#[derive(clap::Args, Debug)]
pub struct RenderArgs {
	/// Output directory for glyphs. Required unless `--tar` or `--dry-run` is given.
	///
	/// A missing directory is created. If it exists and is not empty, the command stops,
	/// unless `--force` is given.
	#[arg(
		long,
		short = 'o',
		conflicts_with = "tar",
		required_unless_present_any = ["tar", "dry_run"]
	)]
	pub output_directory: Option<String>,

	/// Write glyphs as a tar to stdout. Mutually exclusive with `--output-directory`.
	#[arg(long, short = 't', conflicts_with = "output_directory")]
	pub tar: bool,

	/// Replace the output directory if it is not empty. Everything in it is deleted.
	///
	/// The current directory, any directory containing it, and the home directory are
	/// never replaced.
	#[arg(long, conflicts_with = "tar")]
	pub force: bool,

	/// Quantize SDF values to multiples of this step: 1, 2, 4, 8, 16, 32 or 64.
	///
	/// Larger steps make the glyphs compress much better, at the cost of precision:
	/// 1 = 1/32 px (default, full precision), 2 = 1/16 px, 4 = 1/8 px, 8 = 1/4 px, …
	#[arg(long, default_value_t = 1, value_parser = parse_sdf_step)]
	pub sdf_step: u8,

	/// Print the fonts that would be rendered, with their source files, and stop.
	///
	/// Nothing is rendered or written, and no output directory is needed. Each source file
	/// is listed with its family, weight, width and style, in order of precedence.
	#[arg(long)]
	pub dry_run: bool,

	/// Hidden argument to allow specifying the dummy renderer.
	#[arg(long, hide = true)]
	pub dummy: bool,

	/// Hidden argument to render glyphs in just a single thread.
	#[arg(long, hide = true)]
	pub single_thread: bool,
}

impl Default for RenderArgs {
	fn default() -> Self {
		Self {
			output_directory: None,
			tar: false,
			force: false,
			sdf_step: 1,
			dry_run: false,
			dummy: false,
			single_thread: false,
		}
	}
}

/// Parses and validates the `--sdf-step` value.
fn parse_sdf_step(value: &str) -> Result<u8, String> {
	let step = value
		.parse::<u8>()
		.ok()
		.filter(|step| step.is_power_of_two() && *step <= MAX_SDF_STEP)
		.ok_or_else(|| format!("must be a power of two from 1 to {MAX_SDF_STEP}"))?;
	Ok(step)
}

impl RenderArgs {
	/// Creates the [`Writer`]: a tar written to `stdout`, or the output directory,
	/// prepared by [`prepare_output_directory`], which honours `--force`.
	///
	/// # Errors
	///
	/// Returns an error if neither `--tar` nor `--output-directory` is set, or if the
	/// output directory cannot be prepared.
	pub fn get_writer<'a, W: Write + Send + Sync + 'static>(
		&self,
		stdout: &'a mut W,
	) -> Result<Writer<'a>> {
		if self.tar {
			eprintln!("Rendering glyphs as tar to stdout.");
			return Ok(Writer::new_tar(stdout));
		}
		let Some(output_directory) = self.output_directory.as_deref() else {
			bail!("either --output-directory or --tar is required");
		};
		let out_dir = prepare_output_directory(output_directory, self.force)?;
		eprintln!("Rendering glyphs to directory: {out_dir:?}");
		Ok(Writer::new_file(path::absolute(out_dir)?))
	}

	/// Creates the [`Renderer`].
	pub fn get_renderer(&self) -> Result<Renderer> {
		Renderer::new(self.dummy).with_sdf_step(self.sdf_step)
	}

	/// Whether rendering runs in parallel.
	pub fn parallel(&self) -> bool {
		!self.single_thread
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use clap::Parser;

	#[derive(Parser, Debug)]
	struct Cli {
		#[command(flatten)]
		render: RenderArgs,
	}

	#[test]
	fn test_parse_defaults() {
		let cli = Cli::try_parse_from(["test", "-t"]).unwrap();
		assert_eq!(cli.render.output_directory, None);
		assert!(cli.render.tar);
		assert!(!cli.render.force);
		assert_eq!(cli.render.sdf_step, 1);
		assert!(cli.render.parallel());

		// `Default` matches the CLI defaults.
		let default = RenderArgs::default();
		assert_eq!(default.sdf_step, cli.render.sdf_step);
		assert_eq!(default.output_directory, cli.render.output_directory);
		assert_eq!(default.force, cli.render.force);
		assert!(default.get_renderer().is_ok());
	}

	#[test]
	fn test_output_is_required() {
		// Without `-o` or `-t` there is no implicit output directory.
		let err = Cli::try_parse_from(["test"]).unwrap_err();
		assert!(err.to_string().contains("--output-directory"), "{err}");

		// The same holds for `RenderArgs` built in code.
		let err = RenderArgs::default()
			.get_writer(&mut Vec::<u8>::new())
			.err()
			.unwrap();
		assert!(
			err.to_string().contains("--output-directory or --tar"),
			"{err}"
		);
	}

	#[test]
	fn test_force_requires_output_directory() {
		assert!(Cli::try_parse_from(["test", "-t", "--force"]).is_err());
		let cli = Cli::try_parse_from(["test", "-o", "dir", "--force"]).unwrap();
		assert!(cli.render.force);
	}

	#[test]
	fn test_get_writer_keeps_non_empty_directory_without_force() {
		let temp = tempfile::tempdir().unwrap();
		let dir = temp.path().join("glyphs");
		std::fs::create_dir(&dir).unwrap();
		std::fs::write(dir.join("notes.txt"), "keep").unwrap();
		let mut args = RenderArgs {
			output_directory: Some(dir.to_str().unwrap().to_string()),
			..Default::default()
		};

		let err = args.get_writer(&mut Vec::<u8>::new()).err().unwrap();
		assert!(err.to_string().contains("--force"), "{err}");
		assert!(dir.join("notes.txt").is_file());

		args.force = true;
		assert!(args.get_writer(&mut Vec::<u8>::new()).is_ok());
		assert!(!dir.join("notes.txt").exists());
	}

	#[test]
	fn test_parse_sdf_step() {
		for step in ["1", "2", "4", "8", "16", "32", "64"] {
			let cli = Cli::try_parse_from(["test", "-t", "--sdf-step", step]).unwrap();
			assert_eq!(cli.render.sdf_step.to_string(), step);
			assert!(cli.render.get_renderer().is_ok());
		}
		for step in ["0", "3", "128", "256", "-4", "abc", ""] {
			let arg = format!("--sdf-step={step}");
			let err = Cli::try_parse_from(["test", "-t", &arg]).unwrap_err();
			assert!(err.to_string().contains("power of two"), "{step}: {err}");
		}
	}

	#[test]
	fn test_parse_flags() {
		let cli = Cli::try_parse_from(["test", "-o", "dir", "--dummy", "--single-thread"]).unwrap();
		assert_eq!(cli.render.output_directory.as_deref(), Some("dir"));
		assert!(cli.render.dummy);
		assert!(!cli.render.parallel());
	}

	#[test]
	fn test_dry_run_needs_no_output() {
		let cli = Cli::try_parse_from(["test", "--dry-run"]).unwrap();
		assert!(cli.render.dry_run);
		assert!(cli.render.output_directory.is_none() && !cli.render.tar);
		// An output can still be given, e.g. when `--dry-run` is added to a real command.
		assert!(Cli::try_parse_from(["test", "--dry-run", "-o", "dir", "--force"]).is_ok());
	}

	#[test]
	fn test_tar_conflicts_with_output_directory() {
		assert!(Cli::try_parse_from(["test", "-t", "-o", "dir"]).is_err());
	}
}
