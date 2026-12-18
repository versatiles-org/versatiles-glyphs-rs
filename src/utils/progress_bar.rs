//! The progress bar of the CLI.
//!
//! With the `cli` feature, it is an [`indicatif`] progress bar on stderr. Without it, e.g. in
//! a WebAssembly build, [`ProgressBar`] shows nothing, so `indicatif` is not a dependency.

#[cfg(feature = "cli")]
pub use indicatif::ProgressBar;
#[cfg(feature = "cli")]
use indicatif::{ProgressDrawTarget, ProgressStyle};

/// Creates and returns an [`indicatif::ProgressBar`] preconfigured for
/// console output. This function sets a default style and automatically
/// hides progress in test contexts.
///
/// # Arguments
///
/// * `len` - The total length or count for the progress bar.
///
/// # Returns
///
/// A [`ProgressBar`] that:
/// - Draws to stderr by default (hidden during tests).
/// - Uses a template displaying a wide progress bar, the current position,
///   total length, and a precise ETA.
///
/// # Example
///
/// ```
/// use versatiles_glyphs::utils::get_progress_bar;
///
/// let pb = get_progress_bar(100);
/// pb.inc(10);
/// assert_eq!(pb.position(), 10);
/// ```
#[cfg(feature = "cli")]
pub fn get_progress_bar(len: u64) -> ProgressBar {
	#[cfg(not(test))]
	let target: ProgressDrawTarget = ProgressDrawTarget::stderr();
	#[cfg(test)]
	let target: ProgressDrawTarget = ProgressDrawTarget::hidden();

	ProgressBar::with_draw_target(Some(len), target)
		.with_position(0)
		.with_style(
			ProgressStyle::with_template("{wide_bar} {pos:>8}/{len:8} {eta_precise:8}").unwrap(),
		)
}

/// A progress bar that shows nothing, used without the `cli` feature.
///
/// It has the methods of [`indicatif::ProgressBar`] that the library calls.
#[cfg(not(feature = "cli"))]
#[derive(Debug)]
pub struct ProgressBar;

#[cfg(not(feature = "cli"))]
impl ProgressBar {
	/// Does nothing.
	pub fn inc(&self, _delta: u64) {}

	/// Does nothing.
	pub fn finish(&self) {}
}

/// Returns a progress bar that shows nothing. With the `cli` feature, this is an
/// [`indicatif`] progress bar on stderr instead.
#[cfg(not(feature = "cli"))]
pub fn get_progress_bar(_len: u64) -> ProgressBar {
	ProgressBar
}
