use vello_gpu::peniko::ImageQuality;

/// How a texture is sampled when drawn.
#[derive(Clone, Copy, Debug)]
pub struct ImageOptions {
	/// `Low` is nearest-neighbour (crisp pixel art); `Medium`/`High` filter.
	pub quality: ImageQuality,
	/// Extra opacity multiplier, 0.0..=1.0.
	pub alpha: f32,
}

impl Default for ImageOptions {
	fn default() -> Self {
		Self {
			quality: ImageQuality::Medium,
			alpha: 1.0,
		}
	}
}

impl ImageOptions {
	/// Nearest-neighbour sampling.
	pub fn pixelated() -> Self {
		Self {
			quality: ImageQuality::Low,
			..Self::default()
		}
	}
}
