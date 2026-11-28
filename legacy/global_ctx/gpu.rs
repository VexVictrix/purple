use std::sync::Arc;

use winit::window::Window;

use crate::prelude::*;

pub struct Gpu {
	pub window: Arc<Window>,
	pub surface: wgpu::Surface<'static>,
	pub surface_format: wgpu::TextureFormat,
	pub device: Arc<wgpu::Device>,
	pub queue: wgpu::Queue,
	pub config: wgpu::SurfaceConfiguration,
	pub renderer: vello_gpu::Renderer,
	pub resources: vello_gpu::Resources,
	pub texture_bindings: vello_gpu::TextureBindings,
} // end struct Gpu

impl Gpu {
	pub fn fork(&self, window: Arc<Window>) -> Self {
		
	}
}

impl Gpu {
	
	// pub fn new_image(&mut self, image: &mut crate::canvas::image::Image) {
	// 	let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
	// 		label: Some("Image Upload Encoder"),
	// 	});

	// 	let image_id: vello_common::paint::ImageId = self.renderer.upload_image(&mut self.resources, &self.device, &self.queue, &mut encoder, &image.image);
	// 	image.id = Some(image_id);
	// } // end fn new_image


	pub async fn new(window: Arc<Window>) -> Self {

		let resolution: Dimensions = window.inner_size().into();
		let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
			backends: wgpu::Backends::VULKAN | wgpu::Backends::METAL | wgpu::Backends::GL,
			flags: wgpu::InstanceFlags::empty(),
			memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
			backend_options: wgpu::BackendOptions::default(),
			display: None,
		});
		let surface = instance.create_surface(window.clone()).expect("could not create surface");
		let adapter: wgpu::Adapter = instance.request_adapter (
			&wgpu::RequestAdapterOptions {
				power_preference: wgpu::PowerPreference::HighPerformance,
				compatible_surface: Some(&surface),
				force_fallback_adapter: false,
				apply_limit_buckets: false,
			}, // end RequestAdapterOptions
		).await.expect("could not request adapter");
		let info = adapter.get_info();

		info!("Using adapter: {} ({:?}, {:?})", info.name, info.backend, info.device_type);

		let (device, queue) = adapter.request_device(&wgpu::DeviceDescriptor {
			required_features: wgpu::Features::empty(),
			required_limits: adapter.limits(),
			label: None,
			memory_hints: Default::default(),
			trace: wgpu::Trace::Off,
			experimental_features: wgpu::ExperimentalFeatures::disabled(),
		}).await.unwrap();
		
		let surface_caps = surface.get_capabilities(&adapter);
		
		let surface_format = surface_caps.formats[0];
		
		let present_mode = if surface_caps.present_modes.contains(&wgpu::PresentMode::Immediate) {
			wgpu::PresentMode::Immediate
		} else if surface_caps.present_modes.contains(&wgpu::PresentMode::AutoNoVsync) {
			wgpu::PresentMode::AutoNoVsync
		} else { wgpu::PresentMode::Fifo };

		let alpha_mode = surface_caps.alpha_modes[0];
		let config = wgpu::SurfaceConfiguration {
			usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
			format: surface_format,
			width: (resolution.width as u32).max(1),
			height: (resolution.height as u32).max(1),
			present_mode,
			desired_maximum_frame_latency: 2,
			alpha_mode,
			color_space: wgpu::SurfaceColorSpace::Auto,
			view_formats: vec![],
		}; // end let config
		surface.configure(&device, &config);

		let render_target_config = vello_gpu::RenderTargetConfig {
			format: surface_format,
			width: config.width.max(1) as u16,
			height: config.height.max(1) as u16,
		};
		
		let renderer = vello_gpu::Renderer::new(&device, &queue, &render_target_config);
		
		let texture_bindings = vello_gpu::TextureBindings::new();

		return Self {
			
			window,
			surface,
			surface_format,
			device: Arc::new(device),
			queue,
			config,
			renderer: renderer.0,
			resources: renderer.1,
			texture_bindings,

		}; // end return Self
	} // end fn new
}

