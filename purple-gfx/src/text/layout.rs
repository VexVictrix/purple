use std::borrow::Cow;

use std::sync::Arc;

use parley::{AlignmentOptions, FontFamily, FontStyle, FontWeight, LineHeight, StyleProperty};

use super::{Fonts, TextStyle};
use crate::color::Color;
use crate::math::Dimensions;

/// Shaped, line-broken text, ready to draw any number of times (put it in
/// a [`Text`](crate::scene::Text) node).
///
/// Building a layout (shaping, line breaking) is the expensive part of
/// text; keep it around while the text and style don't change. Cloning is
/// cheap (it's an `Arc`). Immediate layers cache layouts for you (see
/// [`Builder::text`](crate::scene::Builder::text)).
#[derive(Clone)]
pub struct TextLayout {
	pub(crate) layout: Arc<parley::Layout<Color>>,
}

impl std::fmt::Debug for TextLayout {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.debug_struct("TextLayout")
			.field("width", &self.width())
			.field("height", &self.height())
			.field("lines", &self.line_count())
			.finish_non_exhaustive()
	}
}

impl TextLayout {
	pub fn new(fonts: &Fonts, text: &str, style: &TextStyle) -> Self {
		let family: Cow<'_, str> = match &style.font {
			Some(font) => Cow::Borrowed(font),
			None => Cow::Owned(fonts.default_family()),
		};
		let mut layout = fonts.with_context(|font_cx, layout_cx| {
			let mut builder = layout_cx.ranged_builder(font_cx, text, 1.0, true);
			builder.push_default(StyleProperty::FontFamily(FontFamily::Source(family)));
			builder.push_default(StyleProperty::FontSize(style.size));
			builder.push_default(StyleProperty::Brush(style.color));
			builder.push_default(StyleProperty::FontWeight(FontWeight::new(style.weight)));
			if style.italic {
				builder.push_default(StyleProperty::FontStyle(FontStyle::Italic));
			}
			builder.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
				style.line_height,
			)));
			if style.letter_spacing != 0.0 {
				builder.push_default(StyleProperty::LetterSpacing(style.letter_spacing));
			}
			builder.push_default(StyleProperty::Underline(style.underline));
			builder.push_default(StyleProperty::Strikethrough(style.strikethrough));
			builder.build(text)
		});

		// Alignment is applied while breaking lines, so it must be set first.
		layout.set_alignment(style.align, AlignmentOptions::default());
		layout.break_all_lines(style.max_width);
		Self { layout: Arc::new(layout) }
	}

	/// Width of the widest line, in pixels.
	pub fn width(&self) -> f32 {
		self.layout.width()
	}

	/// Total height of all lines, in pixels.
	pub fn height(&self) -> f32 {
		self.layout.height()
	}

	pub fn size(&self) -> Dimensions<f64> {
		Dimensions::new(self.width() as f64, self.height() as f64)
	}

	/// Distance from the top to the first line's baseline, for lining text
	/// up with other things.
	pub fn first_baseline(&self) -> f32 {
		self.layout.first_baseline().unwrap_or(0.0)
	}

	pub fn line_count(&self) -> usize {
		self.layout.len()
	}

	/// The parley layout, for anything purple doesn't wrap (hit-testing, carets).
	pub fn parley(&self) -> &parley::Layout<Color> {
		&self.layout
	}
}
