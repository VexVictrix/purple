//! Copies a window's backbuffer canvas onto its surface.

/// Compiled from `src/window/present.wesl` by build.rs (same as `wesl::include_wesl!`,
/// without making wesl a runtime dependency).
const SHADER: &str = include_str!(concat!(env!("OUT_DIR"), "/present.wgsl"));

/// The present pipeline for one surface view format. Shared by every
/// window whose surface uses that format.
pub(crate) struct Presenter {
	pipeline: wgpu::RenderPipeline,
	layout: wgpu::BindGroupLayout,
}

impl Presenter {
	pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
		let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
			label: Some("purple present"),
			source: wgpu::ShaderSource::Wgsl(SHADER.into()),
		});
		let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
			label: Some("purple present"),
			entries: &[
				wgpu::BindGroupLayoutEntry {
					binding: 0,
					visibility: wgpu::ShaderStages::FRAGMENT,
					ty: wgpu::BindingType::Texture {
						sample_type: wgpu::TextureSampleType::Float { filterable: false },
						view_dimension: wgpu::TextureViewDimension::D2,
						multisampled: false,
					},
					count: None,
				},
				wgpu::BindGroupLayoutEntry {
					binding: 1,
					visibility: wgpu::ShaderStages::FRAGMENT,
					ty: wgpu::BindingType::Buffer {
						ty: wgpu::BufferBindingType::Uniform,
						has_dynamic_offset: false,
						min_binding_size: None,
					},
					count: None,
				},
			],
		});
		let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
			label: Some("purple present"),
			bind_group_layouts: &[Some(&layout)],
			immediate_size: 0,
		});
		let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
			label: Some("purple present"),
			layout: Some(&pipeline_layout),
			vertex: wgpu::VertexState {
				module: &module,
				entry_point: Some("vs_main"),
				compilation_options: Default::default(),
				buffers: &[],
			},
			primitive: wgpu::PrimitiveState::default(),
			depth_stencil: None,
			multisample: wgpu::MultisampleState::default(),
			fragment: Some(wgpu::FragmentState {
				module: &module,
				// sRGB targets decode first, so the hardware encode is undone.
				entry_point: Some(if format.is_srgb() { "fs_main_srgb" } else { "fs_main" }),
				compilation_options: Default::default(),
				targets: &[Some(wgpu::ColorTargetState {
					format,
					blend: None,
					write_mask: wgpu::ColorWrites::ALL,
				})],
			}),
			multiview_mask: None,
			cache: None,
		});
		Self { pipeline, layout }
	}

	/// The canvas-size uniform for one window (see [`write_size`](Self::write_size)).
	pub(crate) fn size_buffer(device: &wgpu::Device) -> wgpu::Buffer {
		device.create_buffer(&wgpu::BufferDescriptor {
			label: Some("purple present size"),
			size: 16,
			usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
			mapped_at_creation: false,
		})
	}

	/// Set the part of the canvas texture that is shown. Lands before the
	/// next submit.
	pub(crate) fn write_size(queue: &wgpu::Queue, buffer: &wgpu::Buffer, width: u32, height: u32) {
		let mut bytes = [0u8; 16];
		bytes[..4].copy_from_slice(&width.to_le_bytes());
		bytes[4..8].copy_from_slice(&height.to_le_bytes());
		queue.write_buffer(buffer, 0, &bytes);
	}

	/// Bind a canvas texture and its size uniform. Only needed again when
	/// the canvas reallocates its texture.
	pub(crate) fn bind_group(
		&self,
		device: &wgpu::Device,
		source: &wgpu::TextureView,
		size: &wgpu::Buffer,
	) -> wgpu::BindGroup {
		device.create_bind_group(&wgpu::BindGroupDescriptor {
			label: Some("purple present"),
			layout: &self.layout,
			entries: &[
				wgpu::BindGroupEntry {
					binding: 0,
					resource: wgpu::BindingResource::TextureView(source),
				},
				wgpu::BindGroupEntry {
					binding: 1,
					resource: size.as_entire_binding(),
				},
			],
		})
	}

	pub(crate) fn draw(
		&self,
		encoder: &mut wgpu::CommandEncoder,
		target: &wgpu::TextureView,
		source: &wgpu::BindGroup,
	) {
		let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
			label: Some("purple present"),
			color_attachments: &[Some(wgpu::RenderPassColorAttachment {
				view: target,
				depth_slice: None,
				resolve_target: None,
				ops: wgpu::Operations {
					load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
					store: wgpu::StoreOp::Store,
				},
			})],
			depth_stencil_attachment: None,
			timestamp_writes: None,
			occlusion_query_set: None,
			multiview_mask: None,
		});
		pass.set_pipeline(&self.pipeline);
		pass.set_bind_group(0, source, &[]);
		pass.draw(0..3, 0..1);
	}
}
