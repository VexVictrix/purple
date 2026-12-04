use super::Redraw;
use super::layer::LayerShell;
use crate::math::Dimensions;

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
	/// How often the window draws. Default: [`Redraw::Continuous`].
	pub redraw: Redraw,
	/// Web only: id of an existing `<canvas>` to use instead of appending a new one.
	pub canvas_id: Option<String>,
	/// Open as a layer surface (a panel, wallpaper, overlay, ...) instead of
	/// a normal window. Wayland only; see [`layer`](super::layer).
	pub layer_shell: Option<LayerShell>,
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

	pub fn with_redraw(mut self, redraw: Redraw) -> Self {
		self.redraw = redraw;
		self
	}

	/// Shorthand: `true` for [`Redraw::Continuous`], `false` for [`Redraw::OnDemand`].
	pub fn with_continuous(self, continuous: bool) -> Self {
		self.with_redraw(if continuous {
			Redraw::Continuous
		} else {
			Redraw::OnDemand
		})
	}

	/// Open as a layer surface: a panel, dock, wallpaper, launcher or
	/// overlay that belongs to the desktop (see [`layer`](super::layer)). The
	/// size is the size asked for; 0 on an axis stretches the surface between
	/// its two anchors on that axis. Title, decorations, min size, resizable
	/// and fullscreen don't apply. Wayland only: opening fails elsewhere.
	pub fn with_layer_shell(mut self, layer_shell: LayerShell) -> Self {
		self.layer_shell = Some(layer_shell);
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
			redraw: Redraw::Continuous,
			canvas_id: None,
			layer_shell: None,
		}
	}
}
