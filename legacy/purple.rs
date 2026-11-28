use std::{collections::HashMap, sync::Arc};
use winit::{application::ApplicationHandler, dpi::LogicalSize, event::MouseScrollDelta, event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy}, window::{self, WindowAttributes, WindowId}};
use crate::{global_ctx::{self, context::{PurpleWindowEvent::{self, CreateWindow}}}, prelude::*};

#[cfg(target_os = "windows")]
use winit::platform::windows::{WindowAttributesExtWindows, WindowExtWindows};

pub type EventLoopCallback = dyn FnMut(&mut WindowContext);

pub struct Purple<'a> {
	pub initializer: Box<dyn FnMut(&mut crate::global_ctx::GlobalContext)>,
	pub global_ctx: Option<GlobalContext>,
	pub windows: HashMap<WindowId, WindowContext<'a>>,
	pub proxy: EventLoopProxy<PurpleWindowEvent>,
} // end struct Purple

impl<'a> Purple<'a> {
	pub fn new (initializer: impl FnMut(&mut crate::global_ctx::GlobalContext) + 'static) {
		let event_loop: EventLoop<PurpleWindowEvent> = EventLoop::<PurpleWindowEvent>::with_user_event().build().unwrap();
		event_loop.set_control_flow(ControlFlow::Wait);
		//let mut purple = Self { eloop, config, context: None, state: State::new((resolution.width, resolution.height)), canvas: crate::canvas::Canvas::new(resolution.width, resolution.height) };
		let mut purple = Self {
			initializer: Box::new(initializer),
			global_ctx: None,
			windows: HashMap::new(),
			proxy: event_loop.create_proxy(),
		}; let _ = event_loop.run_app(&mut purple);
	} // end fn new
} // end impl Purple

impl<'a> ApplicationHandler<PurpleWindowEvent> for Purple<'a> {
	fn resumed(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {

		let proxy = self.proxy.clone();
		let ptr = &mut self.global_ctx as *mut Option<GlobalContext>;
		#[cfg(target_arch = "wasm32")]
		{	wasm_bindgen_futures::spawn_local(async move {
				let mut result = GlobalContext::new(proxy).await;
				unsafe { *ptr = Some(result); }
			}); // end spawn_local
		} // end web global context initializer
		#[cfg(not(target_arch = "wasm32"))]
		{	async_std::task::block_on ( async move {
				let result = GlobalContext::new(proxy).await;
				unsafe { *ptr = Some(result); }
			}); // end block_on
		} // end native global context initializer

		//let mut icon = None;
		//if let Some(icon_image) = &mut self.config.icon {
		//	log!("Icon image found");
		//	let Dimensions { width, height } = icon_image.size();
		//	let icon_data = icon_image.get_bytes();
		//	icon = Some(Icon::from_rgba(icon_data, width as u32, height as u32).unwrap());
		//} // end if let Some(icon_image)

		// let mut window_attributes = window::WindowAttributes::default()
		// .with_title(self.config.title.as_str())
		// .with_fullscreen(if self.config.fullscreen { FULLSCREEN } else { WINDOWED })
		// .with_resizable(true)
		// .with_decorations(!self.config.disable_decorations)
		// .with_min_inner_size(winit::dpi::PhysicalSize::new(40, 40))
		// .with_resizable(self.config.resizeable);

		// #[allow(unused_mut)]
		// let mut resolution = self.config.resolution;

		// #[cfg(target_arch = "wasm32")]
		// if let Some(canvas_id) = &self.config.canvas_id {
		// 	use winit::platform::web::WindowAttributesExtWebSys;
		// 	if let Some(canvas) = crate::web::get_canvas(canvas_id) {
		// 		if canvas.has_attribute("width") && canvas.has_attribute("height") {
		// 			resolution = (canvas.width(), canvas.height()).into();
		// 		} window_attributes = window_attributes.with_canvas(Some(canvas));
		// 	} else { panic!("Could not find specified canvas"); }
		// } // end if let Some(canvas_id)

		// window_attributes = window_attributes.with_inner_size(winit::dpi::PhysicalSize::new(resolution.width, resolution.height));
		// let window = Arc::new(event_loop.create_window(window_attributes).unwrap());

		// #[cfg(target_arch = "wasm32")]
		// if self.config.canvas_id.is_none() {
		// 	crate::web::add_canvas(window.clone());
		// } // end if canvas_id.is_none()

		// let ptr = &mut self.context as *mut Option<Context>;
		// #[cfg(target_arch = "wasm32")]
		// {	wasm_bindgen_futures::spawn_local(async move {
		// 		let mut result = Context::new(window.clone()).await;
		// 		//result.resize(resolution.width as u32, resolution.height as u32);
		// 		unsafe { *ptr = Some(result); }
		// 		window.clone().request_redraw();
		// 	}); // end spawn_local
		// } // end cfg wasm32

		// #[cfg(not(target_arch = "wasm32"))]
		// {	async_std::task::block_on ( async move {
		// 		let result = Context::new(window.clone()).await;
		// 		unsafe { *ptr = Some(result); }
		// 		//window.set_window_icon(icon);
		// 		window.clone().request_redraw();
		// 	}); // end block_on
		// } // end cfg not wasm32

	} // end fn resumed
	fn window_event(&mut self,
		event_loop: &winit::event_loop::ActiveEventLoop,
		window_id: winit::window::WindowId,
		event: winit::event::WindowEvent,
	) { // begin fn window_event

		if self.global_ctx.is_none() { return; }
		let mut global_ctx = self.global_ctx.as_mut().unwrap();
		if !self.windows.contains_key(&window_id) { return; };
		let mut window_ctx = self.windows.get_mut(&window_id).unwrap();

		match event {
			winit::event::WindowEvent::RedrawRequested => {
				window_ctx.state.update();
				let eloop = window_ctx.eloop.as_mut() as *mut EventLoopCallback;
				unsafe { (*eloop)(window_ctx); }
				window_ctx.render();
				
				if window_ctx.state.exiting { self.windows.remove(&window_id); }
			} // end RedrawRequested
			winit::event::WindowEvent::Resized(size) => {
				if window_ctx.window.is_resizable() == false { window_ctx.window.set_maximized(false); }
				let logical_size = size.to_logical::<f64>(window_ctx.window.scale_factor());
				window_ctx.state.resize_event = Some(logical_size);
			} // end Resized
			winit::event::WindowEvent::CloseRequested => { window_ctx.state.exiting = true; }
			winit::event::WindowEvent::CursorMoved { device_id: _, position } => {
				let logical_position = position.to_logical::<f64>(window_ctx.window.scale_factor());
				window_ctx.state.mouse = Some((logical_position.x, logical_position.y).into());
			} // end CursorMoved
			winit::event::WindowEvent::CursorLeft { device_id: _ } => { window_ctx.state.mouse = None; }
			winit::event::WindowEvent::KeyboardInput { device_id: _, event, is_synthetic: _ } => { window_ctx.state.keyboard_event(event); }
			winit::event::WindowEvent::MouseInput { device_id: _, state, button } => { window_ctx.state.button_event(button, state); }
			winit::event::WindowEvent::MouseWheel { device_id: _, delta, phase: _ } => {
				match delta {
					MouseScrollDelta::LineDelta(x, y) => { window_ctx.state.wheel = y; window_ctx.state.wheel_x = x; }
					MouseScrollDelta::PixelDelta(pos) => { window_ctx.state.wheel = pos.y as f32 / 100.0; window_ctx.state.wheel_x = pos.x as f32 / 100.0; }
				} // end match delta
			} // end MouseWheel
			_ => {} // default case
		} // end match event
	} // end fn window_event
	fn user_event(&mut self, event_loop: &ActiveEventLoop, event: PurpleWindowEvent) {

	}
} // end impl ApplicationHandler