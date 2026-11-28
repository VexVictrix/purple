use std::sync::Arc;

use vello_common::peniko::{self, Blob, ImageFormat};

use crate::{global_ctx::Context, prim::Dimensions};

#[derive(Clone)]
pub struct Image {
	pub id: u64,
	pub width: u32,
	pub height: u32,
} // end struct Image

// impl Image {
// 	pub fn new(bytes: Vec<u8>, context: &mut Context) -> Self {
// 		let data = image::load_from_memory(&bytes).unwrap();
// 		let image_buf = data.into_rgba8(); // owned ImageBuffer<Rgba<u8>, Vec<u8>>
// 		let (width, height) = (image_buf.width(), image_buf.height());
// 		let raw_pixels: Vec<u8> = image_buf.into_raw(); // Vec<u8> we can own
// 		let image: peniko::ImageData = peniko::ImageData {
// 			width,
// 			height,
// 			data: Blob::new(Arc::new(raw_pixels.clone())),
// 			format: ImageFormat::Rgba8,
// 			alpha_type: peniko::ImageAlphaType::Alpha,
// 		};
// 		return Self { image };
// 	} // end fn new
// 	pub fn new_raw(bytes: Vec<u8>, width: u32, height: u32, context: &mut Context) -> Self {
// 		let raw_pixels = bytes;
// 		let image = peniko::ImageData {
// 			width,
// 			height,
// 			data: Blob::new(Arc::new(raw_pixels.clone())),
// 			format: ImageFormat::Rgba8,
// 			alpha_type: peniko::ImageAlphaType::Alpha,
// 		};
// 		return Self { image };
// 	} // end fn new_raw
// 	pub fn size(&self) -> Dimensions {
// 		Dimensions { width: self.width as f64, height: self.height as f64 }
// 	} // end fn size
// } // end impl Image

// impl Drop for Image {

// }