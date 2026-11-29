use std::collections::HashMap;

use crosslog::prelude::error;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::WindowId;

use super::AppContext;
use super::state::WindowState;
use crate::gpu::{Gpu, GpuOptions};
use crate::{Error, Result};

/// Entry point for windowed apps.
pub struct Purple;

impl Purple {
	/// Set up the GPU, call `init` to open windows, and run until the last
	/// window closes. Everything runs on the main thread.
	///
	/// On native this returns when the app exits. On the web it returns
	/// immediately and the browser drives the app.
	pub fn run(init: impl FnOnce(&mut AppContext) + 'static) -> Result<()> {
		Self::run_with(GpuOptions::default(), init)
	}

	/// [`Purple::run`] with GPU options, e.g. `GpuOptions::default().force_webgl()`.
	pub fn run_with(options: GpuOptions, init: impl FnOnce(&mut AppContext) + 'static) -> Result<()> {
		let event_loop = EventLoop::<GpuReady>::with_user_event()
			.build()
			.map_err(|e| Error::EventLoop(e.to_string()))?;
		event_loop.set_control_flow(ControlFlow::Wait);
		#[allow(unused_mut)]
		let mut runner = Runner {
			gpu_options: Some(options),
			init: Some(Box::new(init)),
			app: None,
			windows: HashMap::new(),
			#[cfg(target_arch = "wasm32")]
			proxy: event_loop.create_proxy(),
			error: None,
		};
		#[cfg(not(target_arch = "wasm32"))]
		{
			event_loop
				.run_app(&mut runner)
				.map_err(|e| Error::EventLoop(e.to_string()))?;
			runner.error.map_or(Ok(()), Err)
		}
		#[cfg(target_arch = "wasm32")]
		{
			use winit::platform::web::EventLoopExtWebSys;
			event_loop.spawn_app(runner);
			Ok(())
		}
	}
}

/// The GPU finished initializing (sent on the web; native blocks instead).
pub(crate) struct GpuReady(Result<Gpu>);

type InitFn = Box<dyn FnOnce(&mut AppContext)>;

struct Runner {
	gpu_options: Option<GpuOptions>,
	init: Option<InitFn>,
	/// `None` until the GPU is ready.
	app: Option<AppContext>,
	windows: HashMap<WindowId, WindowState>,
	#[cfg(target_arch = "wasm32")]
	proxy: winit::event_loop::EventLoopProxy<GpuReady>,
	error: Option<Error>,
}

impl ApplicationHandler<GpuReady> for Runner {
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		let Some(options) = self.gpu_options.take() else { return };
		#[cfg(not(target_arch = "wasm32"))]
		self.gpu_ready(event_loop, pollster::block_on(Gpu::new_with(options)));
		#[cfg(target_arch = "wasm32")]
		{
			let _ = event_loop;
			let proxy = self.proxy.clone();
			wasm_bindgen_futures::spawn_local(async move {
				let _ = proxy.send_event(GpuReady(Gpu::new_with(options).await));
			});
		}
	}

	fn user_event(&mut self, event_loop: &ActiveEventLoop, GpuReady(gpu): GpuReady) {
		self.gpu_ready(event_loop, gpu);
	}

	fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
		let (Some(app), Some(window)) = (self.app.as_mut(), self.windows.get_mut(&id)) else {
			return;
		};
		if window.event(app, event) {
			self.windows.remove(&id);
		}
		self.after_callback(event_loop);
	}

	fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
		self.windows.clear();
	}
}

impl Runner {
	fn gpu_ready(&mut self, event_loop: &ActiveEventLoop, gpu: Result<Gpu>) {
		let gpu = match gpu {
			Ok(gpu) => gpu,
			Err(e) => {
				error!("purple: {e}");
				self.error = Some(e);
				event_loop.exit();
				return;
			}
		};
		let mut app = AppContext::new(gpu);
		if let Some(init) = self.init.take() {
			init(&mut app);
		}
		self.app = Some(app);
		self.after_callback(event_loop);
	}

	/// Open requested windows, and exit when asked to or when none is left.
	fn after_callback(&mut self, event_loop: &ActiveEventLoop) {
		let Some(app) = self.app.as_mut() else { return };
		for (config, handler) in std::mem::take(&mut app.pending) {
			match WindowState::open(event_loop, app.gpu(), config, handler) {
				Ok(window) => {
					self.windows.insert(window.window.id(), window);
				}
				Err(e) => {
					error!("purple: {e}");
					self.error.get_or_insert(e);
				}
			}
		}
		if std::mem::take(&mut app.exit) {
			self.windows.clear();
		}
		if self.windows.is_empty() {
			event_loop.exit();
		}
	}
}
