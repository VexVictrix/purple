use std::borrow::Cow;

use parley::{AlignmentOptions, FontFamily, FontStyle, FontWeight, LineHeight, StyleProperty};

pub use parley::Alignment;

use super::Fonts;
use crate::prim::{Color, Dimensions};

/// How text looks. Sizes are physical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
	pub size: f32,
	pub color: Color,
	/// A CSS-style font list, e.g. `"Inter, sans-serif"`. `None` uses
	/// [`Fonts::default_family`].
	pub font: Option<String>,
	/// 100 (thin) to 900 (black); 400 is regular, 700 bold.
	pub weight: f32,
	pub italic: bool,
	/// Line height as a multiple of the font size.
	pub line_height: f32,
	/// Extra space between letters, in pixels.
	pub letter_spacing: f32,
	/// Wrap lines longer than this many pixels. `None` only breaks at newlines.
	pub max_width: Option<f32>,
	/// Horizontal alignment of lines (within `max_width`, or the widest line).
	pub align: Alignment,
	pub underline: bool,
	pub strikethrough: bool,
}

impl Default for TextStyle {
	fn default() -> Self {
		Self {
			size: 16.0,
			color: Color::BLACK,
			font: None,
			weight: 400.0,
			italic: false,
			line_height: 1.2,
			letter_spacing: 0.0,
			max_width: None,
			align: Alignment::Start,
			underline: false,
			strikethrough: false,
		}
	}
}

impl TextStyle {
	pub fn new(size: f32, color: impl Into<Color>) -> Self {
		Self {
			size,
			color: color.into(),
			..Self::default()
		}
	}

	pub fn with_font(mut self, font: impl Into<String>) -> Self {
		self.font = Some(font.into());
		self
	}

	pub fn with_weight(mut self, weight: f32) -> Self {
		self.weight = weight;
		self
	}

	pub fn bold(self) -> Self {
		self.with_weight(700.0)
	}

	pub fn italic(mut self) -> Self {
		self.italic = true;
		self
	}

	pub fn with_line_height(mut self, line_height: f32) -> Self {
		self.line_height = line_height;
		self
	}

	pub fn with_letter_spacing(mut self, spacing: f32) -> Self {
		self.letter_spacing = spacing;
		self
	}

	pub fn with_max_width(mut self, max_width: f32) -> Self {
		self.max_width = Some(max_width);
		self
	}

	pub fn with_align(mut self, align: Alignment) -> Self {
		self.align = align;
		self
	}

	pub fn underlined(mut self) -> Self {
		self.underline = true;
		self
	}

	pub fn struck(mut self) -> Self {
		self.strikethrough = true;
		self
	}
}

/// Shaped, line-broken text, ready to draw any number of times with
/// [`Canvas::draw_text`](crate::canvas::Canvas::draw_text).
///
/// Building a layout (shaping, line breaking) is the expensive part of
/// text; keep it around while the text and style don't change.
pub struct TextLayout {
	pub(crate) layout: parley::Layout<Color>,
}

impl TextLayout {
	pub fn new(fonts: &Fonts, text: &str, style: &TextStyle) -> Self {
		let mut guard = fonts.lock();
		let inner = &mut *guard;
		let family: Cow<'_, str> = match &style.font {
			Some(font) => Cow::Owned(font.clone()),
			None => Cow::Owned(inner.default_family().to_owned()),
		};
		let mut builder = inner.layout_cx.ranged_builder(&mut inner.font_cx, text, 1.0, true);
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
		let mut layout = builder.build(text);
		drop(guard);

		// Alignment is applied while breaking lines, so it must be set first.
		layout.set_alignment(style.align, AlignmentOptions::default());
		layout.break_all_lines(style.max_width);
		Self { layout }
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
