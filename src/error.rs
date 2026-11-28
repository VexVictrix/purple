use crate::prim::Dimensions;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
	#[error("no suitable GPU adapter: {0}")]
	NoAdapter(String),
	#[error("could not create GPU device: {0}")]
	RequestDevice(String),
	#[error("invalid size {width}x{height} (each side must be 1..={max})")]
	InvalidSize { width: u32, height: u32, max: u32 },
	#[error("size mismatch: expected {expected:?}, got {actual:?}")]
	SizeMismatch {
		expected: Dimensions<u32>,
		actual: Dimensions<u32>,
	},
	#[error("pixel data is {actual} bytes, expected {expected} (width * height * 4)")]
	InvalidPixelData { expected: usize, actual: usize },
	#[error("render failed: {0}")]
	Render(#[from] vello_gpu::RenderError),
	#[error("shader error:\n{0}")]
	Shader(String),
	#[error("font error: {0}")]
	Font(String),
	#[error("window error: {0}")]
	Window(String),
	#[error("event loop error: {0}")]
	EventLoop(String),
	#[error("reading pixels back from the GPU failed: {0}")]
	Readback(String),
	#[cfg(feature = "image")]
	#[error("could not decode image: {0}")]
	Image(#[from] image::ImageError),
}
