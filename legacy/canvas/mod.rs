
use glifo::DrawSink;
use vello_common::kurbo::Stroke;
use vello_gpu::{Renderer, Scene};
use vello_gpu::peniko::ImageBrush;
use wgpu::Texture;

//pub mod image;
//pub mod text;

use crate::prelude::*;
//use crate::canvas::image::Image;

pub struct Canvas { pub scene: Scene, pub texture: Option<Texture> }

impl Canvas {
	pub fn new(width: impl Into<f64>, height: impl Into<f64>) -> Self {
		return Self {
			scene: Scene::new(width.into() as u16, height.into() as u16),
			texture: None,
		};
	}
	pub fn clear(&mut self, color: impl Into<Color>) {
		self.scene.reset();
		let color = color.into();
		self.scene.set_paint(vello_common::paint::Color::from_rgba8(color.r, color.g, color.b, color.a));
		self.scene.fill_rect(&vello_common::kurbo::Rect { x0: 0.0, y0: 0.0, x1: self.width() as f64, y1: self.height() as f64 });
	}
	pub fn reset(&mut self) { self.scene.reset(); }
	pub fn fill(&mut self, color: impl Into<Color>, transform: Affine, shape: &impl vello_common::kurbo::Shape) {
		let color = color.into();
		self.scene.set_paint(vello_common::paint::Color::from_rgba8(color.r, color.g, color.b, color.a));
		self.scene.set_transform(transform.0);
		let shape = shape.to_path(0.1);
		self.scene.fill_path(&shape);
	} // end fn fill
	pub fn stroke(&mut self, stroke_width: impl Into<f64>, color: impl Into<Color>, transform: Affine, shape: &impl vello_common::kurbo::Shape) {
		let color = color.into();
		self.scene.set_paint(vello_common::paint::Color::from_rgba8(color.r, color.g, color.b, color.a));
		self.scene.set_transform(transform.0);
		let shape = shape.to_path(0.1);
		self.scene.set_stroke(Stroke { width: stroke_width.into(), ..Default::default() });
		self.scene.stroke_path(&shape);
	} // end fn stroke
	// pub fn draw_image(&mut self, image: &mut Image, transform: Affine) {
		
	// 	todo!()

	// } // end fn draw_image
	pub fn width(&self) -> u16 { return self.scene.width(); }
	pub fn height(&self) -> u16 { return self.scene.height(); }
	
} // end impl Canvas
