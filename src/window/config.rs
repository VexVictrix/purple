use crate::prim::Dimensions;

/// How a window is created. Sizes are physical pixels.
#[derive(Clone, Debug)]
pub struct WindowConfig {
	pub title: String,
	pub size: Dimensions<u32>,
	pub min_size: Option<Dimensions<u32>>,
	pub fullscreen: bool,
	pub decorations: bool,
	pub resizable: bool,
	/// Wait for the display's refresh before showing a frame (no tearing).
	pub vsync: bool,
	/// Redraw every frame (games, animation). When false, the window only
	/// redraws on input, resize, or [`WindowContext::request_redraw`](super::WindowContext::request_redraw).
	pub continuous: bool,
	/// Web only: id of an existing `<canvas>` to use instead of appending a new one.
	pub canvas_id: Option<String>,
}

impl WindowConfig {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn with_title(mut self, title: impl Into<String>) -> Self {
		self.title = title.into();
		self
	}

	pub fn with_size(mut self, width: u32, height: u32) -> Self {
		self.size = Dimensions::new(width, height);
		self
	}

	pub fn with_min_size(mut self, width: u32, height: u32) -> Self {
		self.min_size = Some(Dimensions::new(width, height));
		self
	}

	pub fn with_fullscreen(mut self, fullscreen: bool) -> Self {
		self.fullscreen = fullscreen;
		self
	}

	pub fn with_decorations(mut self, decorations: bool) -> Self {
		self.decorations = decorations;
		self
	}

	pub fn with_resizable(mut self, resizable: bool) -> Self {
		self.resizable = resizable;
		self
	}

	pub fn with_vsync(mut self, vsync: bool) -> Self {
		self.vsync = vsync;
		self
	}

	pub fn with_continuous(mut self, continuous: bool) -> Self {
		self.continuous = continuous;
		self
	}

	pub fn with_canvas_id(mut self, canvas_id: impl Into<String>) -> Self {
		self.canvas_id = Some(canvas_id.into());
		self
	}
}

impl Default for WindowConfig {
	fn default() -> Self {
		Self {
			title: "Purple Application".into(),
			size: Dimensions::new(960, 540),
			min_size: None,
			fullscreen: false,
			decorations: true,
			resizable: true,
			vsync: true,
			continuous: true,
			canvas_id: None,
		}
	}
}
