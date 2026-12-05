//! The glyph metrics MapLibre Native accepts, see [`GlyphTooLarge`].

use crate::geometry::BBox;
use std::{error::Error, fmt};

/// `width` and `height` must be below this.
const MAX_SIZE: i64 = 256;
/// `left` and `top` must be in this range.
const OFFSET_RANGE: std::ops::Range<i64> = -128..128;
/// `advance` must be below this.
const MAX_ADVANCE: u32 = 256;

/// The metrics of a glyph that MapLibre Native would drop.
///
/// MapLibre Native drops every glyph whose `width` or `height` is 256 or more, whose `left` or
/// `top` lies outside −128…127, or whose `advance` is 256 or more
/// ([`glyph_pbf.cpp`](https://github.com/maplibre/maplibre-native/blob/main/src/mln/text/glyph_pbf.cpp)).
/// MapLibre GL JS has no such limits, so a glyph beyond them would show up in the browser but
/// not in Native apps. The [`Renderer`](super::Renderer) shrinks such glyphs to fit before it
/// computes their SDF, and reports their original metrics with this type in
/// [`RenderedGlyph::shrunk`](super::RenderedGlyph::shrunk). Capping the size this way also
/// keeps a broken font from costing much time and memory. If a glyph doesn't fit even after
/// shrinking, e.g. because its coordinates are not finite, the renderer returns this type as
/// an error.
///
/// `width` and `height` are the size of the glyph without the SDF border, as in the PBF.
/// They are 0 for a glyph without an outline. The values are `i64`, because a broken font
/// can have coordinates far beyond `i32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlyphTooLarge {
	/// Width in pixels, without the SDF border.
	pub width: i64,
	/// Height in pixels, without the SDF border.
	pub height: i64,
	/// Offset of the bitmap from the cursor, in pixels.
	pub left: i64,
	/// Offset of the bitmap's top from the baseline, in pixels.
	pub top: i64,
	/// Horizontal advance in pixels.
	pub advance: u32,
}

impl GlyphTooLarge {
	/// Returns an error if the given metrics exceed MapLibre Native's limits.
	pub(super) fn check(
		width: i64,
		height: i64,
		left: i64,
		top: i64,
		advance: u32,
	) -> Result<(), Self> {
		if width < MAX_SIZE
			&& height < MAX_SIZE
			&& OFFSET_RANGE.contains(&left)
			&& OFFSET_RANGE.contains(&top)
			&& advance < MAX_ADVANCE
		{
			Ok(())
		} else {
			Err(Self {
				width,
				height,
				left,
				top,
				advance,
			})
		}
	}
}

/// The factor, at most 1, by which a glyph must be scaled around its origin so that its
/// metrics fit MapLibre Native's limits, see [`GlyphTooLarge`].
///
/// `bbox` is the glyph's outline in pixels, relative to the cursor and the baseline, and
/// `advance` its advance in pixels, both before rounding. The limits are applied with a
/// margin of up to 2 px, for the rounding of the box to whole pixels and the sub-pixel shift
/// that centers the outline in its rounded advance.
pub(super) fn fit_factor(bbox: &BBox, advance: f64) -> f64 {
	let mut factor: f64 = 1.0;
	let mut limit = |value: f64, max: f64| {
		if value > max {
			factor = factor.min(max / value);
		}
	};

	limit(advance, 254.0);
	if !bbox.is_empty() {
		limit(bbox.max.x - bbox.min.x, 253.0);
		limit(bbox.max.y - bbox.min.y, 253.0);
		// `left` is `floor(min.x)`, from -128 to 127.
		limit(-bbox.min.x, 126.0);
		limit(bbox.min.x, 126.0);
		// `top` is `ceil(max.y) - 24`, from -128 to 127, so `max.y` is from -104 to 151.
		limit(bbox.max.y, 150.0);
		limit(-bbox.max.y, 103.0);
	}
	factor
}

impl fmt::Display for GlyphTooLarge {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(
			f,
			"glyph is {}×{} px with left {}, top {} and advance {}, beyond what MapLibre Native accepts (size and advance below 256, left and top from -128 to 127)",
			self.width, self.height, self.left, self.top, self.advance
		)
	}
}

impl Error for GlyphTooLarge {}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_within_limits() {
		assert!(GlyphTooLarge::check(0, 0, 0, 0, 0).is_ok());
		assert!(GlyphTooLarge::check(255, 255, -128, 127, 255).is_ok());
		assert!(GlyphTooLarge::check(255, 255, 127, -128, 255).is_ok());
	}

	#[test]
	fn test_beyond_limits() {
		for (w, h, l, t, a) in [
			(256, 0, 0, 0, 0),
			(0, 256, 0, 0, 0),
			(0, 0, -129, 0, 0),
			(0, 0, 128, 0, 0),
			(0, 0, 0, -129, 0),
			(0, 0, 0, 128, 0),
			(0, 0, 0, 0, 256),
		] {
			let err = GlyphTooLarge::check(w, h, l, t, a).unwrap_err();
			assert_eq!(
				(err.width, err.height, err.left, err.top, err.advance),
				(w, h, l, t, a)
			);
		}
	}

	#[test]
	fn test_display() {
		let err = GlyphTooLarge::check(300, 20, -5, 10, 40).unwrap_err();
		assert_eq!(
			err.to_string(),
			"glyph is 300×20 px with left -5, top 10 and advance 40, beyond what MapLibre Native accepts (size and advance below 256, left and top from -128 to 127)"
		);
	}

	fn bbox(min: (f64, f64), max: (f64, f64)) -> BBox {
		let mut bbox = BBox::new();
		bbox.include_point(&crate::geometry::Point::new(min.0, min.1));
		bbox.include_point(&crate::geometry::Point::new(max.0, max.1));
		bbox
	}

	#[test]
	fn test_fit_factor() {
		// Within the limits: no shrinking.
		assert_eq!(
			fit_factor(&bbox((-100.0, -50.0), (150.0, 140.0)), 240.0),
			1.0
		);
		// Each limit on its own.
		assert_eq!(fit_factor(&bbox((0.0, 0.0), (506.0, 10.0)), 0.0), 0.5);
		assert_eq!(fit_factor(&bbox((0.0, -300.0), (10.0, 206.0)), 0.0), 0.5);
		assert_eq!(fit_factor(&bbox((-252.0, 0.0), (-240.0, 10.0)), 0.0), 0.5);
		assert_eq!(fit_factor(&bbox((252.0, 0.0), (260.0, 10.0)), 0.0), 0.5);
		assert_eq!(fit_factor(&bbox((0.0, 0.0), (10.0, 300.0)), 0.0), 0.5);
		assert_eq!(fit_factor(&bbox((0.0, -300.0), (10.0, -206.0)), 0.0), 0.5);
		assert_eq!(fit_factor(&BBox::new(), 508.0), 0.5);
		// The strictest limit wins.
		assert_eq!(fit_factor(&bbox((0.0, 0.0), (506.0, 10.0)), 1016.0), 0.25);
	}
}
