use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use vello_gpu::kurbo::{Rect, Stroke};
use vello_gpu::peniko::ImageBrush;
use vello_gpu::{Config, ImageSource, RectU16, RenderTarget, Renderer, Resources, Scene, TextureBindings, TextureId};
use wgpu::TextureFormat::{self, Rgba8Unorm, Rgba8UnormSrgb};
use wgpu::{Extent3d, TexelCopyBufferLayout, TextureDimension, TextureUsages, TextureViewDimension};
use winit::event_loop::EventLoopProxy;
use winit::window::{Window, WindowId};
use crate::prim::{Affine, Color};
use crate::window::{WindowConfig, WindowContext};

pub enum PurpleWindowEvent {
	RedrawRequest(WindowId),
	CreateWindow(crate::window::config::WindowConfig, Box<dyn FnMut(&mut WindowContext)>),
}

#[derive(Clone)]
pub struct GlobalContext {
	pub device: Arc<wgpu::Device>,
	pub queue: wgpu::Queue,
	pub texture_bindings: vello_gpu::TextureBindings,
	pub proxy: EventLoopProxy<PurpleWindowEvent>,
} // end struct Context

impl GlobalContext {
	pub async fn new(proxy: EventLoopProxy<PurpleWindowEvent>) -> Self {
		
		let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
			backends: wgpu::Backends::VULKAN | wgpu::Backends::METAL | wgpu::Backends::GL,
			flags: wgpu::InstanceFlags::empty(),
			memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
			backend_options: wgpu::BackendOptions::default(),
			display: None,
		});
		let adapter: wgpu::Adapter = instance.request_adapter (
			&wgpu::RequestAdapterOptions {
				power_preference: wgpu::PowerPreference::HighPerformance,
				compatible_surface: None,
				force_fallback_adapter: false,
				apply_limit_buckets: false,
			}, // end RequestAdapterOptions
		).await.expect("could not request adapter");
		let info = adapter.get_info();
		let (device, queue) = adapter.request_device(&wgpu::DeviceDescriptor {
			required_features: wgpu::Features::empty(),
			required_limits: adapter.limits(),
			label: None,
			memory_hints: Default::default(),
			trace: wgpu::Trace::Off,
			experimental_features: wgpu::ExperimentalFeatures::disabled(),
		}).await.unwrap();

		return Self {
			device: Arc::new(device),
			queue,
			texture_bindings: TextureBindings::new(),
			proxy: proxy.clone(),
		}

	} // end fn new
	pub async fn create_window(&self, config: WindowConfig, eloop: impl FnMut(&mut WindowContext) + 'static) {
		let eloop = Box::new(eloop);
		let _ = self.proxy.send_event(PurpleWindowEvent::CreateWindow(config, eloop));
	}
}  // end impl Context

// 	pub fn render(&mut self, canvas: &Canvas) {
		
// 		let surface_texture = match self.gpu.surface.get_current_texture() {
// 			wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
// 			wgpu::CurrentSurfaceTexture::Timeout => { return; }
// 			wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => { return; }
// 			wgpu::CurrentSurfaceTexture::Occluded => { return; }
// 			wgpu::CurrentSurfaceTexture::Validation => { return; }
// 		};

// 		let view = surface_texture
// 			.texture
// 			.create_view(&wgpu::TextureViewDescriptor::default());

// 		let mut encoder = self.gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
// 			label: Some("PostProcess Encoder"),
// 		});

// 		let _ = self.gpu.renderer.render(
// 			&canvas.scene,
// 			&mut self.gpu.resources,
// 			&mut encoder,
// 			RenderTarget {
// 				view: &view,
// 				depth_view: None,
// 			},
// 			&self.gpu.texture_bindings,
// 			vello_gpu::RenderOptions::default(),
// 		);

// 		self.gpu.queue.submit(Some(encoder.finish()));
// 		self.gpu.queue.present(surface_texture);

// 	} // end fn render
// } // end impl Context

// impl Context {
// 	pub fn clear(&mut self, canvas: &mut Canvas, color: impl Into<Color>) {
// 		canvas.reset();
// 		let color = color.into();
// 		canvas.scene.set_paint(vello_common::paint::Color::from_rgba8(color.r, color.g, color.b, color.a));
// 		canvas.scene.fill_rect(&vello_common::kurbo::Rect { x0: 0.0, y0: 0.0, x1: canvas.width() as f64, y1: canvas.height() as f64 });
// 	}
// 	pub fn reset(&mut self, canvas: &mut Canvas) { canvas.scene.reset(); }
// 	pub fn fill(&mut self, canvas: &mut Canvas, color: impl Into<Color>, transform: Affine, shape: &impl vello_common::kurbo::Shape) {
// 		let color = color.into();
// 		canvas.scene.set_paint(vello_common::paint::Color::from_rgba8(color.r, color.g, color.b, color.a));
// 		canvas.scene.set_transform(transform.0);
// 		let shape = shape.to_path(0.1);
// 		canvas.scene.fill_path(&shape);
// 	} // end fn fill
// 	pub fn stroke(&mut self, canvas: &mut Canvas, stroke_width: impl Into<f64>, color: impl Into<Color>, transform: Affine, shape: &impl vello_common::kurbo::Shape) {
// 		let color = color.into();
// 		canvas.scene.set_paint(vello_common::paint::Color::from_rgba8(color.r, color.g, color.b, color.a));
// 		canvas.scene.set_transform(transform.0);
// 		let shape = shape.to_path(0.1);
// 		canvas.scene.set_stroke(Stroke { width: stroke_width.into(), ..Default::default() });
// 		canvas.scene.stroke_path(&shape);
// 	} // end fn stroke
// 	pub fn draw_image(&mut self, canvas: &mut Canvas, image: &Image, transform: Affine) {

// 		let texture_id = TextureId(image.id);
// 		let imagesource = ImageSource::external_texture(texture_id, vello_gpu::TextureRegion::Rect(RectU16::new(0, 0, image.width as u16, image.height as u16)), true);

// 		let brush = vello_gpu::Image {
// 			image: imagesource,
// 			sampler: vello_gpu::peniko::ImageSampler {
// 				x_extend: vello_gpu::peniko::Extend::Pad,
// 				y_extend: vello_gpu::peniko::Extend::Pad,
// 				quality: vello_gpu::peniko::ImageQuality::Medium,
// 				alpha: 1.0,
// 			},
// 		};

// 		canvas.scene.set_paint(brush);
// 		canvas.scene.fill_rect(&Rect::new(0.0, 0.0, image.width as f64, image.height as f64));

// 	} // end fn draw_image
// 	pub fn draw_canvas(&mut self, dst: &mut Canvas, src: &mut Canvas) {

// 		let texture_view = texture.create_view(&wgpu::wgt::TextureViewDescriptor {
// 			label: None,
// 			format: Some(Rgba8UnormSrgb),
// 			dimension: Some(TextureViewDimension::D2),
// 			usage: Some(TextureUsages::TEXTURE_BINDING),
// 			aspect: wgpu::TextureAspect::All,
// 			base_mip_level: 0,
// 			mip_level_count: Some(1),
// 			base_array_layer: 0,
// 			array_layer_count: None
// 		});

// 		let mut encoder = self.gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
// 			label: Some("PostProcess Encoder"),
// 		});

// 		let _ = self.gpu.renderer.render(
// 			&src.scene,
// 			&mut self.gpu.resources,
// 			&mut encoder,
// 			RenderTarget {
// 				view: &view,
// 				depth_view: None,
// 			},
// 			&self.gpu.texture_bindings,
// 			vello_gpu::RenderOptions::default(),
// 		);

// 		self.gpu.queue.submit(Some(encoder.finish()));
// 		self.gpu.queue.present(surface_texture);

// 		let canvas_result = self.gpu.renderer.render(src, self.gpu.resources, , target, texture_bindings, options)
		
// 		let brush = vello_gpu::Image {
// 			image: src.scene
// 		}

// 	}
// 	pub fn new_texture(&mut self, width: impl Into<f64>, height: impl Into<f64>) -> Texture {

// 		let texture_size = wgpu::Extent3d {
// 			width: width.into() as u32,
// 			height: height.into() as u32,
// 			depth_or_array_layers: 1,
// 		};

// 		let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
// 			label: None,
// 			size: texture_size,
// 			mip_level_count: 1,
// 			sample_count: 1,
// 			dimension: wgpu::TextureDimension::D2,
// 			format: Rgba8Unorm,
// 			usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
// 			view_formats: &[TextureFormat::Rgba8UnormSrgb],
// 		});

// 		return texture;

// 	}
// 	pub fn upload_image(&mut self, bytes: Vec<u8>) -> Image {

// 		let data = image::load_from_memory(&bytes).unwrap();
// 		let image_buf = data.into_rgba8();
// 		let (width, height) = (image_buf.width(), image_buf.height());
// 		let processed_image_bytes = image_buf.to_vec();

// 		let texture_size = wgpu::Extent3d {
// 			width,
// 			height,
// 			depth_or_array_layers: 1,
// 		};

// 		let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
// 			label: None,
// 			size: texture_size,
// 			mip_level_count: 1,
// 			sample_count: 1,
// 			dimension: wgpu::TextureDimension::D2,
// 			format: Rgba8Unorm,
// 			usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
// 			view_formats: &[TextureFormat::Rgba8UnormSrgb],
// 		});

// 		let texture_view = texture.create_view(&wgpu::wgt::TextureViewDescriptor {
// 			label: None,
// 			format: Some(Rgba8UnormSrgb),
// 			dimension: Some(TextureViewDimension::D2),
// 			usage: Some(TextureUsages::TEXTURE_BINDING),
// 			aspect: wgpu::TextureAspect::All,
// 			base_mip_level: 0,
// 			mip_level_count: Some(1),
// 			base_array_layer: 0,
// 			array_layer_count: None
// 		});

// 		self.gpu.queue.write_texture(
// 			wgpu::TexelCopyTextureInfoBase { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::default(), aspect: wgpu::TextureAspect::All },
// 			processed_image_bytes.as_slice(),
// 			TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width*4), rows_per_image: Some(height)},
// 			texture_size,
// 		);

// 		self.atlas_counter += 1;

// 		self.gpu.texture_bindings.insert(TextureId(self.atlas_counter), texture_view);

// 		return Image { id: self.atlas_counter, width, height };

// 	}
// } // end impl Context