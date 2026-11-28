use super::Canvas;
use crate::global_ctx::Context;
use crate::{global_ctx::FontContext};
use crate::prim::*;
use glifo::Glyph;
use parley::{AlignmentOptions, FontData, FontFamily, FontFamilyName, StyleProperty};
use vello_common::paint::Color as PaintColor;
use vello_gpu::Resources;

pub use parley::Alignment;

pub struct TextOptions {
	/// Font size, relative to font, to be rendered
	pub font_size: f32,
	/// Color of the font, leaving None keeps original default color(s)
	pub color: Option<Color>,
	/// Position or bounding box for the text to fit in
	pub bbox: BoundingBox,
	/// List of fonts to be used, with index-based precedence
	pub font_names: Option<Vec<String>>,
	/// Horizonal alignment for text
	pub alignment: Alignment,
	/// Whether or not to center vertically
	pub vertical_center: bool,
	pub align_when_overflowing_horizontal: bool,
	pub align_when_overflowing_vertical: bool,
	/// Round to pixel coordinates rather than floating-point positions for glyphs
	pub quantize: bool,
} // end struct TextOptions

impl Default for TextOptions {
	fn default() -> Self {
		return Self {
			font_size: 16.0,
			color: None,
			bbox: BoundingBox::new(0.0, 0.0, 0.0, 0.0),
			font_names: None,
			alignment: Alignment::Left,
			vertical_center: false,
			align_when_overflowing_horizontal: false,
			align_when_overflowing_vertical: false,
			quantize: false,
		}; // end return
	} // end fn default
} // end impl Default for TextOptions

// Create a draw_text function that takes
// pub fn draw_text(canvas: &mut Canvas, text: String, transform: Affine, font_ctx: &mut FontContext, options: TextOptions, resources: &mut Resources) -> Result<crate::prim::BoundingBox, glifo::GlyphRenderError> {

pub fn draw_text(context: &mut Context, text: String, options: &TextOptions) -> crate::canvas::Canvas {

	let mut font_ctx = &mut context.font_context;
	let fonts_names = options.font_names.as_ref().unwrap_or(&font_ctx.fonts);
	let font_families: Vec<FontFamilyName> = fonts_names.iter().map(|f| FontFamilyName::named(f)).collect();

	let mut builder = font_ctx.layout.ranged_builder(&mut font_ctx.context, &text, 1.0, options.quantize);
	builder.push_default(parley::StyleProperty::FontSize(options.font_size as f32));
	builder.push_default(StyleProperty::FontFamily(FontFamily::List(font_families.as_slice().into())));
	let mut layout = builder.build(&text);

	let max_width = options.bbox.width as f32;
	layout.set_alignment(options.alignment, AlignmentOptions { align_when_overflowing: false, last_line_alignment: None });
	layout.break_all_lines(None);

	let mut canvas = Canvas::new(layout.full_width(), layout.height());

	let mut run_y = 0.0;
	for line in layout.lines() {
		for item in line.items() {
			match item {
				parley::PositionedLayoutItem::GlyphRun(glyph_run) => {
					let font: &parley::FontData = glyph_run.run().font();
					let mut glyphs = Vec::new();
					let mut run_x = glyph_run.offset();
					for glyph in glyph_run.glyphs() {
						let g = glifo::Glyph {
							id: glyph.id as u32,
							x: run_x / 5.0,
							y: run_y / 5.0,
						}; glyphs.push(g);
						run_x += glyph.advance;
					} // end for glyph
					let drawing = canvas.scene.glyph_run(&mut context.gpu.resources, font);
					drawing.fill_glyphs(glyphs.into_iter());
				} parley::PositionedLayoutItem::InlineBox(_inline_box) => { }
			}
		} run_y += line.metrics().line_height / layout.scale();
	}

	// for line in layout.lines() {
	// 	run_y += line.metrics().line_height as f32;
	// 	for item in line.items() {
	// 		match item {
	// 			parley::PositionedLayoutItem::GlyphRun(glyph_run) => {
	// 				let font: &parley::FontData = glyph_run.run().font();
	// 				let mut glyphs = Vec::new();
	// 				let mut run_x = glyph_run.offset() as f32 + options.bbox.x as f32;
	// 				match options.alignment {
	// 					Alignment::Left => {}
	// 					Alignment::Center => { relative_x = (options.bbox.width as f32 - prewidth) / 2.0; }
	// 					Alignment::Right => { relative_x = options.bbox.width as f32 - prewidth; }
	// 					Alignment::Justify => { }
	// 				}
	// 				for glyph in glyph_run.glyphs() {
	// 					let g = glifo::Glyph {
	// 						id: glyph.id as u32,
	// 						x: run_x,
	// 						y: run_y,
	// 					}; glyphs.push(g);
	// 					min_x = run_x.min(min_x);
	// 					run_x += glyph.advance;
	// 				} // end for glyph
	// 				let mut drawing = scene.0.glyph_run(resources, font)
	// 				.glyph_transform(transform.0)
	// 				.font_size(options.font_size);
	// 				drawing.fill_glyphs(glyphs.into_iter());
	// 			} parley::PositionedLayoutItem::InlineBox(_inline_box) => { }
	// 		} // end match item
	// 	} // end for item
	// 	run_y -= line.metrics().hanging_advance;
	// } // end for line

	return canvas;

}

// pub fn draw_text(canvas: &mut Canvas, text: String, transform: Affine, font_ctx: &mut FontContext, options: TextOptions, resources: &mut Resources) -> Result<crate::prim::BoundingBox, glifo::GlyphRenderError> {

// 	let fonts_names = options.font_names.as_ref().unwrap_or(&font_ctx.fonts);
// 	let font_families: Vec<FontFamilyName> = fonts_names.iter().map(|f| FontFamilyName::named(f)).collect();

// 	let mut builder = font_ctx.layout.ranged_builder(&mut font_ctx.context, &text, 1.0, options.quantize);
// 	builder.push_default(parley::StyleProperty::FontSize(options.font_size as f32));
// 	builder.push_default(StyleProperty::FontFamily(FontFamily::List(font_families.as_slice().into())));
// 	let mut layout: parley::Layout<[u8; 4]> = builder.build(&text);

// 	let max_width = options.bbox.width as f32;
// 	layout.break_all_lines(Some(max_width));

// 	let parley_alignment = match options.alignment {
// 		Alignment::Left => parley::Alignment::Left,
// 		Alignment::Center => parley::Alignment::Center,
// 		Alignment::Right => parley::Alignment::Right,
// 		Alignment::Justify => parley::Alignment::Justify,
// 	};

// 	layout.set_alignment(parley_alignment, AlignmentOptions { align_when_overflowing: !options.align_when_overflowing_horizontal, last_line_alignment: None });

// 	canvas.0.set_transform(transform.0);
// 	if let Some(color) = options.color.as_ref() {
// 		canvas.0.set_paint(PaintColor::from_rgba8(color.r, color.g, color.b, color.a));
// 	}

// 	// Write code that draws glyphs to the screen.
// 	// If the TextPosition is BoundingBox, draw text with TextOptions.alignment
// 	// If the TextPosition is Point, draw relative to a single point
// 	// Alignment

// 	let prewidth = layout.full_width();
// 	let preheight = layout.height();

// 	let mut relative_x = 0.0;
// 	let mut relative_y = 0.0;

// 	let mut min_y: f32 = options.bbox.y as f32;
// 	let mut min_x = 0.0;

// 	for line in layout.lines() {
// 		run_y += line.metrics().line_height as f32;
// 		for item in line.items() {
// 			match item {
// 				parley::PositionedLayoutItem::GlyphRun(glyph_run) => {
// 					let font: &parley::FontData = glyph_run.run().font();
// 					let mut glyphs = Vec::new();
// 					let mut run_x = glyph_run.offset() as f32 + options.bbox.x as f32;
// 					match options.alignment {
// 						Alignment::Left => {}
// 						Alignment::Center => { relative_x = (options.bbox.width as f32 - prewidth) / 2.0; }
// 						Alignment::Right => { relative_x = options.bbox.width as f32 - prewidth; }
// 						Alignment::Justify => { }
// 					}
// 					for glyph in glyph_run.glyphs() {
// 						let g = glifo::Glyph {
// 							id: glyph.id as u32,
// 							x: run_x,
// 							y: run_y,
// 						}; glyphs.push(g);
// 						min_x = run_x.min(min_x);
// 						run_x += glyph.advance;
// 					} // end for glyph
// 					let mut drawing = scene.0.glyph_run(resources, font)
// 					.glyph_transform(transform.0)
// 					.font_size(options.font_size);
// 					drawing.fill_glyphs(glyphs.into_iter());
// 				} parley::PositionedLayoutItem::InlineBox(_inline_box) => { }
// 			} // end match item
// 		} // end for item
// 		run_y -= line.metrics().hanging_advance;
// 	} // end for line

// 	Ok(crate::prim::BoundingBox {
// 		x: min_x as f64,
// 		y: min_y as f64,
// 		width: layout.width() as f64,
// 		height: layout.height() as f64,
// 	})

// }

