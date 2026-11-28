use winit::window;

use crate::prelude::Dimensions;

const FULLSCREEN: Option<window::Fullscreen> = Some(window::Fullscreen::Borderless(None));
const WINDOWED: Option<window::Fullscreen> = None;

pub struct WindowConfig {
	pub title: String,
	pub resolution: Dimensions,
	pub fullscreen: bool,
	pub canvas_id: Option<String>,
	pub disable_decorations: bool,
	pub resizeable: bool,
} // end struct WindowConfig

impl WindowConfig {
	pub fn new() -> Self { return Self::default(); }
	pub fn with_title(mut self, title: impl Into<String>) -> Self { self.title = title.into(); return self; }
	pub fn with_resolution(mut self, width: impl Into<f64>, height: impl Into<f64>) -> Self { self.resolution = (width.into(), height.into()).into(); return self; }
	pub fn with_fullscreen(mut self, fullscreen: bool) -> Self { self.fullscreen = fullscreen; return self; }
	pub fn with_canvas_id(mut self, canvas_id: impl Into<String>) -> Self { self.canvas_id = Some(canvas_id.into()); return self; }
	//pub fn with_icon(mut self, icon: Option<Image>) -> Self { self.icon = icon; return self; }
	pub fn with_resizable(mut self, resizeable: bool) -> Self { self.resizeable = resizeable; return self; }
	pub fn with_decorations(mut self, decorations: bool) -> Self { self.disable_decorations = !decorations; return self; }
} // end impl WindowConfig

impl Default for WindowConfig {
	fn default() -> Self { return Self {
		title: "Purple Application".into(),
		resolution: (960, 540).into(),
		fullscreen: false,
		canvas_id: None,
		disable_decorations: false,
		resizeable: true,
	}; } // end fn default
} // end impl Default