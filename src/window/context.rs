use winit::window::Window;

use super::{Input, WindowConfig};
use crate::canvas::Canvas;
use crate::gpu::Gpu;
use crate::prim::Dimensions;

/// App-wide state: the GPU, and the ability to open windows or quit.
/// No window is special; each one is opened through this.
pub struct AppContext {
	gpu: Gpu,
	pub(crate) pending: Vec<PendingWindow>,
	pub(crate) exit: bool,
}

pub(crate) struct PendingWindow {
	pub(crate) config: WindowConfig,
	pub(crate) handler: Box<dyn WindowHandler>,
}

impl AppContext {
	pub(crate) fn new(gpu: Gpu) -> Self {
		Self {
			gpu,
			pending: Vec::new(),
			exit: false,
		}
	}

	pub fn gpu(&self) -> &Gpu {
		&self.gpu
	}

	/// Open a window. It appears once the current callback returns.
	///
	/// `handler` is a [`WindowHandler`], or a closure
	/// `|ctx: &mut WindowContext| { ... }` called every frame.
	pub fn create_window(&mut self, config: WindowConfig, handler: impl WindowHandler) {
		self.pending.push(PendingWindow {
			config,
			handler: Box::new(handler),
		});
	}

	/// Close every window and stop the app.
	pub fn exit(&mut self) {
		self.exit = true;
	}
}

/// `Send` when windows run on their own threads (the `threads` feature on
/// native), nothing otherwise. Window handlers must implement it.
#[cfg(threaded)]
pub trait MaybeSend: Send {}
#[cfg(threaded)]
impl<T: Send> MaybeSend for T {}

/// `Send` when windows run on their own threads (the `threads` feature on
/// native), nothing otherwise. Window handlers must implement it.
#[cfg(not(threaded))]
pub trait MaybeSend {}
#[cfg(not(threaded))]
impl<T> MaybeSend for T {}

/// What a window does. Implement it on your own type, or pass a closure
/// (which becomes [`WindowHandler::frame`]).
///
/// With the `threads` feature (native) each window's handler runs on that
/// window's own thread, so it must be `Send`: share data between windows
/// with `Arc<Mutex<..>>` or channels rather than `Rc<RefCell<..>>`.
pub trait WindowHandler: MaybeSend + 'static {
	/// Called once per frame: read input, draw into `ctx.canvas()`.
	/// Purple flushes the canvas and shows it afterwards.
	fn frame(&mut self, ctx: &mut WindowContext);

	/// The user asked to close the window. Return `false` to keep it open.
	fn close_requested(&mut self, _ctx: &mut WindowContext) -> bool {
		true
	}

	/// The window (and its canvas, now cleared) changed size.
	fn resized(&mut self, _ctx: &mut WindowContext) {}
}

impl<F: FnMut(&mut WindowContext) + MaybeSend + 'static> WindowHandler for F {
	fn frame(&mut self, ctx: &mut WindowContext) {
		self(ctx)
	}
}

/// Everything a window's handler can reach during a callback.
pub struct WindowContext<'a> {
	pub(crate) app: &'a mut AppContext,
	pub(crate) window: &'a Window,
	pub(crate) canvas: &'a mut Canvas,
	pub(crate) input: &'a Input,
	pub(crate) delta: f64,
	pub(crate) close: &'a mut bool,
}

impl WindowContext<'_> {
	/// This window's backbuffer, the same size as the window in physical pixels.
	pub fn canvas(&mut self) -> &mut Canvas {
		self.canvas
	}

	pub fn input(&self) -> &Input {
		self.input
	}

	/// Inner size in physical pixels.
	pub fn size(&self) -> Dimensions<u32> {
		self.canvas.size()
	}

	/// Physical pixels per logical pixel (e.g. 2.0 on many HiDPI displays).
	pub fn scale_factor(&self) -> f64 {
		self.window.scale_factor()
	}

	/// Seconds since this window's previous frame.
	pub fn delta(&self) -> f64 {
		self.delta
	}

	pub fn fps(&self) -> f64 {
		if self.delta > 0.0 { 1.0 / self.delta } else { 0.0 }
	}

	pub fn gpu(&self) -> &Gpu {
		self.app.gpu()
	}

	/// App-wide state: open more windows, or quit.
	pub fn app(&mut self) -> &mut AppContext {
		self.app
	}

	/// Shorthand for `ctx.app().create_window(..)`.
	pub fn create_window(&mut self, config: WindowConfig, handler: impl WindowHandler) {
		self.app.create_window(config, handler);
	}

	/// Close this window after the current callback.
	pub fn close(&mut self) {
		*self.close = true;
	}

	/// Draw another frame (only needed when the window isn't `continuous`).
	pub fn request_redraw(&self) {
		self.window.request_redraw();
	}

	pub fn set_title(&self, title: &str) {
		self.window.set_title(title);
	}

	/// The winit window, for anything purple doesn't wrap.
	pub fn winit_window(&self) -> &Window {
		self.window
	}
}
