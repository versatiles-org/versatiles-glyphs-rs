use anyhow::{bail, ensure, Context, Result};
use std::{
	fs,
	path::{Path, PathBuf},
};

/// Prepares the output directory for writing glyphs, without deleting anything by surprise.
///
/// - A missing directory is created.
/// - An existing, empty directory is used as it is.
/// - An existing directory with content is an error, unless `force` is set. Then it is
///   removed with everything in it and created again.
/// - Even with `force`, the current directory, any directory containing it, and the home
///   directory are never removed.
///
/// # Errors
///
/// Returns an error if the path is a file, if the directory is not empty and `force` is
/// not set, if the directory is protected, or if it cannot be removed or created.
///
/// # Examples
///
/// ```
/// use versatiles_glyphs::utils::prepare_output_directory;
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let temp = tempfile::tempdir()?;
/// let dir = temp.path().join("glyphs");
/// let output_path = prepare_output_directory(dir.to_str().unwrap(), false)?;
/// assert!(output_path.is_dir());
/// # Ok(())
/// # }
/// ```
pub fn prepare_output_directory(output_directory: &str, force: bool) -> Result<PathBuf> {
	let output_directory = PathBuf::from(output_directory);

	if output_directory.exists() {
		ensure!(
			output_directory.is_dir(),
			"output path {output_directory:?} exists and is not a directory"
		);
		let is_empty = fs::read_dir(&output_directory)
			.with_context(|| format!("reading directory {output_directory:?}"))?
			.next()
			.is_none();
		if !is_empty {
			ensure!(
				force,
				"output directory {output_directory:?} is not empty. Use --force to replace it and everything in it"
			);
			let canonical = output_directory.canonicalize()?;
			let cwd = std::env::current_dir()?.canonicalize()?;
			let home = std::env::home_dir().and_then(|home| home.canonicalize().ok());
			if is_protected(&canonical, &cwd, home.as_deref()) {
				bail!(
					"refusing to replace {output_directory:?}: it is the current directory, contains it, or is the home directory"
				);
			}
			fs::remove_dir_all(&output_directory)
				.with_context(|| format!("removing directory {output_directory:?}"))?;
		}
	}

	fs::create_dir_all(&output_directory)
		.with_context(|| format!("creating directory {output_directory:?}"))?;

	Ok(output_directory)
}

/// Whether `dir` must never be removed: it is `cwd` or one of its ancestors (including the
/// root), or it is `home`. All paths must be canonical.
fn is_protected(dir: &Path, cwd: &Path, home: Option<&Path>) -> bool {
	cwd.starts_with(dir) || home == Some(dir)
}

#[cfg(test)]
mod tests {
	use super::*;
	use tempfile::tempdir;

	fn entries(dir: &Path) -> Vec<String> {
		let mut names = fs::read_dir(dir)
			.unwrap()
			.map(|e| e.unwrap().file_name().into_string().unwrap())
			.collect::<Vec<_>>();
		names.sort_unstable();
		names
	}

	#[test]
	fn test_creates_missing_directory() {
		let temp = tempdir().unwrap();
		let dir = temp.path().join("a/b/glyphs");

		let prepared = prepare_output_directory(dir.to_str().unwrap(), false).unwrap();

		assert!(prepared.is_dir());
		assert!(entries(&prepared).is_empty());
	}

	#[test]
	fn test_uses_empty_directory() {
		let temp = tempdir().unwrap();
		let dir = temp.path().join("glyphs");
		fs::create_dir(&dir).unwrap();

		let prepared = prepare_output_directory(dir.to_str().unwrap(), false).unwrap();

		assert!(prepared.is_dir());
	}

	#[test]
	fn test_refuses_non_empty_directory_without_force() {
		let temp = tempdir().unwrap();
		let dir = temp.path().join("glyphs");
		fs::create_dir_all(dir.join("sub")).unwrap();
		fs::write(dir.join("notes.txt"), "keep").unwrap();
		fs::write(dir.join("sub/more.txt"), "keep").unwrap();

		let err = prepare_output_directory(dir.to_str().unwrap(), false).unwrap_err();

		assert!(
			err.to_string().contains("is not empty. Use --force"),
			"{err}"
		);
		assert_eq!(entries(&dir), ["notes.txt", "sub"]);
		assert_eq!(
			fs::read_to_string(dir.join("sub/more.txt")).unwrap(),
			"keep"
		);
	}

	#[test]
	fn test_replaces_non_empty_directory_with_force() {
		let temp = tempdir().unwrap();
		let dir = temp.path().join("glyphs");
		fs::create_dir_all(dir.join("sub")).unwrap();
		fs::write(dir.join("notes.txt"), "old").unwrap();

		let prepared = prepare_output_directory(dir.to_str().unwrap(), true).unwrap();

		assert!(prepared.is_dir());
		assert!(entries(&prepared).is_empty());
	}

	#[test]
	fn test_refuses_a_file() {
		let temp = tempdir().unwrap();
		let file = temp.path().join("not_a_dir");
		fs::write(&file, "content").unwrap();

		for force in [false, true] {
			let err = prepare_output_directory(file.to_str().unwrap(), force).unwrap_err();
			assert!(err.to_string().contains("is not a directory"), "{err}");
			assert!(file.is_file());
		}
	}

	#[test]
	fn test_is_protected() {
		let cwd = Path::new("/home/user/projects/map");
		let home = Some(Path::new("/home/user"));

		// The current directory, its ancestors and home are protected.
		for dir in [
			"/home/user/projects/map",
			"/home/user/projects",
			"/home/user",
			"/home",
			"/",
		] {
			assert!(is_protected(Path::new(dir), cwd, home), "{dir}");
		}
		// Subdirectories of the current directory and unrelated directories are not.
		for dir in [
			"/home/user/projects/map/glyphs",
			"/home/user/other",
			"/tmp/glyphs",
		] {
			assert!(!is_protected(Path::new(dir), cwd, home), "{dir}");
		}
		// Without a home directory, only the current directory and its ancestors count.
		assert!(!is_protected(
			Path::new("/srv/home"),
			Path::new("/tmp"),
			None
		));
	}
}
