//! Every window on the event loop's thread: the web, and native with the
//! `threads` feature off.

use std::collections::HashMap;

use crosslog::prelude::error;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};

use crate::app::{AppShared, AppState, Command};
use crate::app::{InitFn, UserEvent};
use crate::gpu::{Gpu, GpuOptions};
use crate::input::convert;
use crate::input::types::WindowInput;
use crate::pacing::Instant;
use crate::window::size;
use crate::window::state::WindowState;
use crate::{AppContext, AppData, WindowId};
use crate::{Error, Result};
use std::sync::Arc;

/// The event loop's handler, with every window on the event loop's thread.
pub(crate) struct Runner<A> {
	shared: Arc<AppShared<A>>,
	gpu_options: Option<GpuOptions>,
	init: Option<InitFn<A>>,
	#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), allow(dead_code))]
	proxy: EventLoopProxy<UserEvent>,
	/// `None` until the GPU is ready.
	state: Option<AppState<A>>,
	windows: HashMap<WindowId, WindowState<A>>,
	by_winit: HashMap<winit::window::WindowId, WindowId>,
	/// A fatal startup error, returned by `run`.
	pub(crate) error: Option<Error>,
}

impl<A: AppData> Runner<A> {
	pub(crate) fn new(
		options: GpuOptions,
		shared: Arc<AppShared<A>>,
		init: InitFn<A>,
		proxy: EventLoopProxy<UserEvent>,
	) -> Self {
		Self {
			shared,
			gpu_options: Some(options),
			init: Some(init),
			proxy,
			state: None,
			windows: HashMap::new(),
			by_winit: HashMap::new(),
			error: None,
		}
	}
}

impl<A: AppData> ApplicationHandler<UserEvent> for Runner<A> {
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		let Some(options) = self.gpu_options.take() else { return };
		#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
		self.gpu_ready(event_loop, pollster::block_on(Gpu::new_with(options)));
		#[cfg(all(target_family = "wasm", target_os = "unknown"))]
		{
			let _ = event_loop;
			let proxy = self.proxy.clone();
			wasm_bindgen_futures::spawn_local(async move {
				let _ = proxy.send_event(UserEvent::GpuReady(Gpu::new_with(options).await));
			});
		}
	}

	fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
		match event {
			UserEvent::GpuReady(gpu) => self.gpu_ready(event_loop, gpu),
			// Only sent by window threads.
			UserEvent::Wake => {}
			UserEvent::Outside => {
				let Some(state) = self.state.as_mut() else { return };
				let messages = state.shared.messenger.take();
				let commands = state.commands.get_mut();
				commands.extend(messages.into_iter().map(|(id, payload)| Command::Send(id, payload)));
				self.after_callback(event_loop);
			}
		}
	}

	fn window_event(&mut self, event_loop: &ActiveEventLoop, id: winit::window::WindowId, event: WindowEvent) {
		let Some(&id) = self.by_winit.get(&id) else { return };
		let Some(input) = convert::window_input(event) else {
			return;
		};
		let (Some(state), Some(window)) = (self.state.as_mut(), self.windows.get_mut(&id)) else {
			return;
		};
		if let WindowInput::Resized(size) = &input {
			window.size.record(PhysicalSize::new(size.width, size.height));
		}
		let app = AppContext {
			event_loop: Some(event_loop),
			state,
		};
		if window.event(&app, input) {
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

impl<A: AppData> Runner<A> {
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
		let state = self.state.insert(AppState::new(gpu, self.shared.clone()));
		if let Some(init) = self.init.take() {
			init(&AppContext {
				event_loop: Some(event_loop),
				state,
			});
		}
		self.after_callback(event_loop);
	}

	fn close(&mut self, id: WindowId) {
		if let Some(window) = self.windows.remove(&id) {
			self.by_winit.remove(&window.window.id());
		}
		if let Some(state) = self.state.as_mut() {
			state.shared.live().remove(&id);
		}
	}

	/// Take over windows opened during the callback, apply queued commands,
	/// and exit when asked to or when no window is left.
	fn after_callback(&mut self, event_loop: &ActiveEventLoop) {
		// Delivering a message runs listeners, which can queue more commands
		// (or open windows), so keep going until nothing is left.
		loop {
			let Some(state) = self.state.as_mut() else { return };
			let opened = std::mem::take(state.opened.get_mut());
			let commands = std::mem::take(state.commands.get_mut());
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
					if let (Some(window), Some(state)) = (self.windows.get_mut(&id), self.state.as_ref())
						&& let Some(setting) = size::apply_platform(&window.window, &window.size, setting)
					{
						window.apply(&state.gpu, setting);
					}
				}
				Command::Send(id, payload) => {
					let (Some(window), Some(state)) = (self.windows.get_mut(&id), self.state.as_mut()) else {
						continue;
					};
					let app = AppContext {
						event_loop: Some(event_loop),
						state,
					};
					if window.deliver(&app, payload) {
						self.close(id);
					}
				}
			}
		}
	}
}
