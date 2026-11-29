use std::collections::HashMap;

use crosslog::prelude::error;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};

use super::context::{AppState, Command};
use super::convert;
use super::pacing::Instant;
use super::state::WindowState;
use super::{AppContext, WindowId};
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
			state: None,
			windows: HashMap::new(),
			by_winit: HashMap::new(),
			#[cfg(all(target_family = "wasm", target_os = "unknown"))]
			proxy: event_loop.create_proxy(),
			error: None,
		};
		#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
		{
			event_loop
				.run_app(&mut runner)
				.map_err(|e| Error::EventLoop(e.to_string()))?;
			runner.error.map_or(Ok(()), Err)
		}
		#[cfg(all(target_family = "wasm", target_os = "unknown"))]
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
	state: Option<AppState>,
	windows: HashMap<WindowId, WindowState>,
	by_winit: HashMap<winit::window::WindowId, WindowId>,
	#[cfg(all(target_family = "wasm", target_os = "unknown"))]
	proxy: winit::event_loop::EventLoopProxy<GpuReady>,
	/// A fatal startup error, returned by `run`.
	error: Option<Error>,
}

impl ApplicationHandler<GpuReady> for Runner {
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		let Some(options) = self.gpu_options.take() else { return };
		#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
		self.gpu_ready(event_loop, pollster::block_on(Gpu::new_with(options)));
		#[cfg(all(target_family = "wasm", target_os = "unknown"))]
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

	fn window_event(&mut self, event_loop: &ActiveEventLoop, id: winit::window::WindowId, event: WindowEvent) {
		let Some(&id) = self.by_winit.get(&id) else { return };
		let Some(input) = convert::window_input(event) else {
			return;
		};
		let (Some(state), Some(window)) = (self.state.as_mut(), self.windows.get_mut(&id)) else {
			return;
		};
		let mut app = AppContext { event_loop, state };
		if window.event(&mut app, input) {
			self.close(id);
		}
		self.after_callback(event_loop);
	}

	/// Request frames that are due and sleep until the next scheduled one
	/// (windows with [`Redraw::TargetFps`](super::Redraw::TargetFps), or
	/// retrying after the surface was unavailable).
	fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
		let now = Instant::now();
		let next = self.windows.values_mut().filter_map(|w| w.poll_scheduled(now)).min();
		event_loop.set_control_flow(match next {
			Some(at) => ControlFlow::WaitUntil(at),
			None => ControlFlow::Wait,
		});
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
		let state = self.state.insert(AppState::new(gpu));
		if let Some(init) = self.init.take() {
			init(&mut AppContext { event_loop, state });
		}
		self.after_callback(event_loop);
	}

	fn close(&mut self, id: WindowId) {
		if let Some(window) = self.windows.remove(&id) {
			self.by_winit.remove(&window.window.id());
		}
		if let Some(state) = self.state.as_mut() {
			state.live.remove(&id);
		}
	}

	/// Take over windows opened during the callback, apply queued commands,
	/// and exit when asked to or when no window is left.
	fn after_callback(&mut self, event_loop: &ActiveEventLoop) {
		// Delivering a message runs listeners, which can queue more commands
		// (or open windows), so keep going until nothing is left.
		loop {
			let Some(state) = self.state.as_mut() else { return };
			let opened = std::mem::take(&mut state.opened);
			let commands = std::mem::take(&mut state.commands);
			if opened.is_empty() && commands.is_empty() {
				break;
			}
			for window in opened {
				self.by_winit.insert(window.window.id(), window.id);
				self.windows.insert(window.id, window);
			}
			self.apply(event_loop, commands);
		}
		if self.windows.is_empty() {
			event_loop.exit();
		}
	}

	fn apply(&mut self, event_loop: &ActiveEventLoop, commands: Vec<Command>) {
		for command in commands {
			match command {
				Command::Close(id) => self.close(id),
				Command::Exit => {
					for id in self.windows.keys().copied().collect::<Vec<_>>() {
						self.close(id);
					}
				}
				Command::Set(id, setting) => {
					if let (Some(window), Some(state)) = (self.windows.get_mut(&id), self.state.as_ref()) {
						window.apply(&state.gpu, setting);
					}
				}
				Command::Send(id, envelope) => {
					let (Some(window), Some(state)) = (self.windows.get_mut(&id), self.state.as_mut()) else {
						continue;
					};
					let mut app = AppContext { event_loop, state };
					if (envelope.deliver)(window, &mut app, envelope.payload) {
						self.close(id);
					}
				}
			}
		}
	}
}
