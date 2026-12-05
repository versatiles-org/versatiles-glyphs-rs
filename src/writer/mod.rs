//! Writers for storing glyph data in files or tar archives.

#[cfg(test)]
mod dummy;
mod file;
mod tar;

use anyhow::{ensure, Result};

trait WriterTrait
where
	Self: Send + Sync,
{
	fn write_file(&mut self, filename: &str, bytes: &[u8]) -> Result<()>;
	fn write_directory(&mut self, dirname: &str) -> Result<()>;
	fn write_link(&mut self, filename: &str, target: &str) -> Result<()>;
	fn finish(&mut self) -> Result<()>;
	#[cfg(test)]
	fn get_inner(&self) -> Option<&[String]>;
}

/// A struct for writing files and directories to various output targets.
pub struct Writer<'a> {
	writer: Box<dyn WriterTrait + 'a>,
	finished: bool,
}

impl<'a> Writer<'a> {
	/// Creates a new `Writer` that writes to a tar archive.
	pub fn new_tar<W: std::io::Write + Send + Sync + 'static>(writer: &'a mut W) -> Self {
		Self {
			writer: Box::new(tar::TarWriter::new(writer)),
			finished: false,
		}
	}

	/// Creates a new `Writer` that writes to a directory on the filesystem.
	pub fn new_file(folder: std::path::PathBuf) -> Self {
		Self {
			writer: Box::new(file::FileWriter::new(folder)),
			finished: false,
		}
	}

	#[cfg(test)]
	/// Creates a new `Writer` that writes to an in-memory buffer.
	pub fn new_dummy() -> Self {
		Self {
			writer: Box::new(dummy::DummyWriter::default()),
			finished: false,
		}
	}

	/// Writes the given bytes to a file with the given filename.
	pub fn write_file(&mut self, filename: &str, bytes: &[u8]) -> Result<()> {
		check_path(filename)?;
		self.writer.write_file(filename, bytes)
	}

	/// Writes `filename` as a hardlink to `target`, a file that was already written.
	pub fn write_link(&mut self, filename: &str, target: &str) -> Result<()> {
		check_path(filename)?;
		check_path(target)?;
		self.writer.write_link(filename, target)
	}

	/// Writes an empty directory with the given name.
	pub fn write_directory(&mut self, dirname: &str) -> Result<()> {
		check_path(dirname.strip_suffix('/').unwrap_or(dirname))?;
		self.writer.write_directory(dirname)
	}

	/// Finishes writing to the output target.
	///
	/// Idempotent: subsequent calls (including the implicit one in [`Drop`])
	/// are no-ops, so explicitly calling `finish()` will not produce duplicate
	/// trailers (e.g. extra zero-padding in a tar archive).
	pub fn finish(&mut self) -> Result<()> {
		if self.finished {
			return Ok(());
		}
		self.finished = true;
		self.writer.finish()
	}

	#[cfg(test)]
	/// Returns the inner buffer of the writer, if available.
	pub fn get_inner(&self) -> Option<&[String]> {
		self.writer.get_inner()
	}
}

/// Checks that `path` is a relative path that stays inside the output: `/`-separated
/// components that are neither empty, `.` nor `..`, and no `\`.
fn check_path(path: &str) -> Result<()> {
	let valid = !path.contains('\\')
		&& path
			.split('/')
			.all(|part| !part.is_empty() && part != "." && part != "..");
	ensure!(valid, "invalid output path {path:?}");
	Ok(())
}

impl Drop for Writer<'_> {
	/// Best-effort finalization. Drop cannot return an error, so a failure
	/// here is logged to stderr and the underlying I/O error is otherwise
	/// dropped. Callers that care about finalize errors should call
	/// [`Writer::finish`] explicitly.
	fn drop(&mut self) {
		if self.finished {
			return;
		}
		if let Err(e) = self.writer.finish() {
			eprintln!("warning: writer finalize failed during drop: {e:#}");
		}
		self.finished = true;
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_check_path() {
		for path in ["index.json", "font/0-255.pbf", "a/b/c"] {
			assert!(check_path(path).is_ok(), "{path:?}");
		}
		for path in [
			"", "/abs", "a//b", "a/", ".", "./a", "..", "../a", "a/../b", "a\\b",
		] {
			assert!(check_path(path).is_err(), "{path:?}");
		}
	}

	#[test]
	fn test_writer_rejects_invalid_paths() {
		let mut writer = Writer::new_dummy();
		assert!(writer.write_directory("font/").is_ok());
		assert!(writer.write_file("font/0-255.pbf", b"").is_ok());
		assert!(writer
			.write_link("font/256-511.pbf", "font/0-255.pbf")
			.is_ok());

		assert!(writer.write_directory("../font/").is_err());
		assert!(writer.write_directory("/").is_err());
		assert!(writer.write_file("../0-255.pbf", b"").is_err());
		assert!(writer.write_file("/tmp/0-255.pbf", b"").is_err());
		assert!(writer.write_link("font/a.pbf", "../b.pbf").is_err());
		assert!(writer.write_link("../a.pbf", "font/b.pbf").is_err());
		assert_eq!(writer.get_inner().unwrap().len(), 3);
	}
}
