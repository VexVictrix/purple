//! Colors, paints and image sampling options.

#[allow(clippy::module_inception)]
mod color;
mod image_options;
mod paint;

pub use color::*;
pub use image_options::ImageOptions;
pub use paint::Paint;
pub use vello_gpu::peniko::{Gradient, ImageQuality};
