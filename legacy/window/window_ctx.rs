use std::sync::Arc;

use vello_gpu::{Config, RenderTarget};
use winit::{event_loop::EventLoopProxy, window::WindowId};

use crate::{canvas::Canvas, global_ctx::GlobalContext, window::{State, WindowConfig}};

pub struct WindowContext<'a> {
	pub window: Arc<winit::window::Window>,
	pub config: WindowConfig,
	pub renderer: vello_gpu::Renderer,
	pub resources: vello_gpu::Resources,
	pub surface: wgpu::Surface<'a>,
	pub state: State,
	pub eloop: Box<crate::purple::EventLoopCallback>,
	pub global_ctx: GlobalContext,
	pub canvas: Canvas,
}

impl<'a> WindowContext<'a> {
	pub fn render(&mut self) {

		let surface_texture = match self.surface.get_current_texture() {
			wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
			wgpu::CurrentSurfaceTexture::Timeout => { return; }
			wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => { return; }
			wgpu::CurrentSurfaceTexture::Occluded => { return; }
			wgpu::CurrentSurfaceTexture::Validation => { return; }
		};
		let view = surface_texture
			.texture
			.create_view(&wgpu::TextureViewDescriptor::default());
		let mut encoder = self.global_ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("PostProcess Encoder"),
		});
		let _ = self.renderer.render(
			&self.canvas.scene,
			&mut self.resources,
			&mut encoder,
			RenderTarget {
				view: &view,
				depth_view: None,
			},
			&self.global_ctx.texture_bindings,
			vello_gpu::RenderOptions::default(),
		);
		self.global_ctx.queue.submit(Some(encoder.finish()));
		self.global_ctx.queue.present(surface_texture);

	}
	// pub fn create_window(&self) -> WindowId {

		

	// }

}
