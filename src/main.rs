//! Command-line interface for VersaTiles glyph generation.
//!
//! This binary provides subcommands for merging or recursively scanning
//! font files into a directory or tar archive of glyphs.

mod commands;
mod font;
mod geometry;
mod protobuf;
mod render;
mod utils;
mod writer;

use anyhow::Result;
use clap::{Parser, Subcommand};

/// Renders SDF glyphs for MapLibre and Mapbox maps from TrueType and OpenType fonts.
///
/// `recurse` converts whole directories of fonts into glyph sets, `merge` combines font files
/// into a single font, and `debug` prints the metrics of rendered glyphs.
#[derive(Parser, Debug)]
#[command(author, version, about, long_about, propagate_version = true)]
struct Cli {
	/// Subcommand to run.
	#[command(subcommand)]
	command: Commands,
}

// The help text of each subcommand is the doc comment of its `Subcommand` struct. A doc comment
// on a variant here would replace it.
#[derive(Subcommand, Debug)]
#[allow(missing_docs)]
enum Commands {
	Merge(commands::merge::Subcommand),
	Recurse(commands::recurse::Subcommand),
	Debug(commands::debug::Subcommand),
}

fn main() -> Result<()> {
	let cli = Cli::parse();
	match &cli.command {
		Commands::Debug(args) => commands::debug::run(args, &mut std::io::stdout())?,
		Commands::Merge(args) => commands::merge::run(args, &mut std::io::stdout())?,
		Commands::Recurse(args) => commands::recurse::run(args, &mut std::io::stdout())?,
	};
	Ok(())
}
