use std::hash::{Hash, Hasher};

pub use parley::Alignment;

use crate::color::Color;

/// How text looks. Sizes are physical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
	pub size: f32,
	pub color: Color,
	/// A CSS-style font list, e.g. `"Inter, sans-serif"`. `None` uses
	/// [`Fonts::default_family`](super::Fonts::default_family).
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

impl TextStyle {
	/// Feed every field to `state`, for caching layouts by content.
	pub(crate) fn hash_into(&self, state: &mut impl Hasher) {
		self.size.to_bits().hash(state);
		self.color.hash(state);
		self.font.hash(state);
		self.weight.to_bits().hash(state);
		self.italic.hash(state);
		self.line_height.to_bits().hash(state);
		self.letter_spacing.to_bits().hash(state);
		self.max_width.map(f32::to_bits).hash(state);
		std::mem::discriminant(&self.align).hash(state);
		self.underline.hash(state);
		self.strikethrough.hash(state);
	}
}
