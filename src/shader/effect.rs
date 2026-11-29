use std::sync::{Arc, Mutex};

use wgpu::naga;

use crate::canvas::Texture;
use crate::gpu::{CANVAS_FORMAT, Gpu};
use crate::{Error, Result};

/// The bindings and helpers effects can use: `source_sample(uv)`,
/// `source_load(pixel)`, `target_size()`, `source_size()`. Appended to
/// plain WGSL effects automatically; WESL users import it from
/// [`WESL_PACKAGE`] as `purple::effect`.
pub const EFFECT_API: &str = include_str!("../../shaders/effect_api.wgsl");

/// Entry points appended to every effect; they call the user's `effect`.
const EFFECT_ENTRY: &str = include_str!("../../shaders/effect_entry.wgsl");

/// purple's WESL package, so effect shaders compiled with wesl can
/// `import purple::effect::{source_sample, target_size};`. Usually you
/// want [`wesl_compiler`], which adds it for you.
#[cfg(feature = "wesl")]
pub static WESL_PACKAGE: wesl::package::StaticPackage = wesl::package::StaticPackage {
	crate_name: "purple",
	root: &WESL_ROOT,
	dependencies: &[],
};

/// A wesl compiler for effect shaders in `dir`: purple's package is
/// available as `purple::effect`, and `effect` is kept even though the
/// module has no entry point. Works in a build.rs or at runtime.
///
/// ```ignore
/// // build.rs (with purple as a build-dependency, features = ["wesl"]):
/// purple::shader::wesl_compiler("shaders")
///     .compile_module(&"package::my_effect".parse().unwrap())
///     .expect("WESL error")
///     .write_artifact("my_effect");
/// // then: Effect::new(&gpu, include_str!(concat!(env!("OUT_DIR"), "/my_effect.wgsl")))
///
/// // or at runtime (native):
/// let wgsl = purple::shader::wesl_compiler("shaders")
///     .compile_module(&"package::my_effect".parse().unwrap())?
///     .to_string();
/// ```
#[cfg(feature = "wesl")]
pub fn wesl_compiler(dir: impl AsRef<std::path::Path>) -> wesl::Compiler<wesl::resolver::StandardResolver> {
	let mut resolver = wesl::resolver::StandardResolver::new(dir);
	resolver.add_package(&WESL_PACKAGE);
	let mut compiler = wesl::Compiler::default().with_resolver(resolver);
	compiler.options.keep = Some(vec!["effect".into()]);
	compiler
}

#[cfg(feature = "wesl")]
static WESL_ROOT: wesl::package::StaticPackageModule = wesl::package::StaticPackageModule {
	name: "purple",
	source: "",
	submodules: &[&wesl::package::StaticPackageModule {
		name: "effect",
		// EFFECT_API with its functions marked `public` (made by build.rs).
		source: include_str!(concat!(env!("OUT_DIR"), "/effect_api.wesl")),
		submodules: &[],
	}],
};

/// How an effect reads its source between pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
	/// Smooth (bilinear) sampling.
	#[default]
	Linear,
	/// Nearest pixel; crisp when scaling pixel art.
	Nearest,
}

/// A full-screen fragment shader that reads one texture and writes a canvas:
/// post-processing, filters, transitions, procedural fills.
///
/// You write one WGSL (or WESL-compiled) function:
///
/// ```wgsl
/// fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
///     let c = source_sample(uv);
///     let grey = dot(c.rgb, vec3f(0.299, 0.587, 0.114));
///     return vec4f(vec3f(grey), c.a);
/// }
/// ```
///
/// and optionally your own parameters, `@group(1) @binding(0) var<uniform> params: MyParams;`,
/// filled from the bytes passed to [`Canvas::apply_effect`](crate::canvas::Canvas::apply_effect).
/// See [`EFFECT_API`] for the helpers available.
///
/// Cheap to clone.
#[derive(Clone)]
pub struct Effect {
	inner: Arc<EffectInner>,
}

struct EffectInner {
	gpu: Gpu,
	pipeline: wgpu::RenderPipeline,
	source_layout: wgpu::BindGroupLayout,
	params_layout: wgpu::BindGroupLayout,
	sampler: wgpu::Sampler,
	buffers: Mutex<Option<Buffers>>,
}

struct Buffers {
	builtin: wgpu::Buffer,
	params: wgpu::Buffer,
}

impl Effect {
	/// Compile an effect. Shader errors are returned (with line numbers
	/// matching `source`) instead of panicking.
	pub fn new(gpu: &Gpu, source: &str) -> Result<Self> {
		Self::with_filter(gpu, source, Filter::Linear)
	}

	pub fn with_filter(gpu: &Gpu, source: &str, filter: Filter) -> Result<Self> {
		// Source compiled with WESL may already contain the API (imported,
		// under mangled names); plain WGSL needs it appended. The user's code
		// comes first so error line numbers match their file.
		let with_entry = format!("{source}\n{EFFECT_ENTRY}");
		let full = if validate(&with_entry).is_ok() {
			with_entry
		} else {
			let full = format!("{source}\n{EFFECT_API}\n{EFFECT_ENTRY}");
			validate(&full)?;
			full
		};
		let device = gpu.device();
		let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
			label: Some("purple effect"),
			source: wgpu::ShaderSource::Wgsl(full.into()),
		});
		let uniform_entry = |binding| wgpu::BindGroupLayoutEntry {
			binding,
			visibility: wgpu::ShaderStages::FRAGMENT,
			ty: wgpu::BindingType::Buffer {
				ty: wgpu::BufferBindingType::Uniform,
				has_dynamic_offset: false,
				min_binding_size: None,
			},
			count: None,
		};
		let source_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
			label: Some("purple effect source"),
			entries: &[
				wgpu::BindGroupLayoutEntry {
					binding: 0,
					visibility: wgpu::ShaderStages::FRAGMENT,
					ty: wgpu::BindingType::Texture {
						sample_type: wgpu::TextureSampleType::Float { filterable: true },
						view_dimension: wgpu::TextureViewDimension::D2,
						multisampled: false,
					},
					count: None,
				},
				wgpu::BindGroupLayoutEntry {
					binding: 1,
					visibility: wgpu::ShaderStages::FRAGMENT,
					ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
					count: None,
				},
				uniform_entry(2),
			],
		});
		let params_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
			label: Some("purple effect params"),
			entries: &[uniform_entry(0)],
		});
		let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
			label: Some("purple effect"),
			bind_group_layouts: &[Some(&source_layout), Some(&params_layout)],
			immediate_size: 0,
		});
		let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
			label: Some("purple effect"),
			layout: Some(&layout),
			vertex: wgpu::VertexState {
				module: &module,
				entry_point: Some("purple_vs"),
				compilation_options: Default::default(),
				buffers: &[],
			},
			primitive: wgpu::PrimitiveState::default(),
			depth_stencil: None,
			multisample: wgpu::MultisampleState::default(),
			fragment: Some(wgpu::FragmentState {
				module: &module,
				entry_point: Some("purple_fs"),
				compilation_options: Default::default(),
				targets: &[Some(wgpu::ColorTargetState {
					format: CANVAS_FORMAT,
					blend: None,
					write_mask: wgpu::ColorWrites::ALL,
				})],
			}),
			multiview_mask: None,
			cache: None,
		});
		let mode = match filter {
			Filter::Linear => wgpu::FilterMode::Linear,
			Filter::Nearest => wgpu::FilterMode::Nearest,
		};
		let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
			label: Some("purple effect"),
			address_mode_u: wgpu::AddressMode::ClampToEdge,
			address_mode_v: wgpu::AddressMode::ClampToEdge,
			mag_filter: mode,
			min_filter: mode,
			..Default::default()
		});
		Ok(Self {
			inner: Arc::new(EffectInner {
				gpu: gpu.clone(),
				pipeline,
				source_layout,
				params_layout,
				sampler,
				buffers: Mutex::new(None),
			}),
		})
	}

	/// Record the effect: read `source`, overwrite every pixel of `target`.
	/// Both may be allocated larger than their size; only their top-left
	/// [`Texture::size`] is read or written.
	pub(crate) fn encode(&self, encoder: &mut wgpu::CommandEncoder, source: &Texture, target: &Texture, params: &[u8]) {
		let inner = &*self.inner;
		let device = inner.gpu.device();
		let queue = inner.gpu.queue();

		let params_size = (params.len().max(16).div_ceil(16) * 16) as u64;
		let mut buffers = inner.buffers.lock().unwrap_or_else(|e| e.into_inner());
		if buffers.as_ref().is_none_or(|b| b.params.size() < params_size) {
			let uniform = |label, size| {
				device.create_buffer(&wgpu::BufferDescriptor {
					label: Some(label),
					size,
					usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
					mapped_at_creation: false,
				})
			};
			*buffers = Some(Buffers {
				builtin: uniform("purple effect builtins", 16),
				params: uniform("purple effect params", params_size),
			});
		}
		let buffers = buffers.as_ref().unwrap();

		// Queue writes land before the next submit, which the caller does
		// right after encoding, so reusing these buffers is safe.
		let mut builtin = [0u8; 16];
		let (source_size, target_size) = (source.size(), target.size());
		for (i, v) in [
			target_size.width,
			target_size.height,
			source_size.width,
			source_size.height,
		]
		.into_iter()
		.enumerate()
		{
			builtin[i * 4..i * 4 + 4].copy_from_slice(&(v as f32).to_le_bytes());
		}
		queue.write_buffer(&buffers.builtin, 0, &builtin);
		let mut padded = params.to_vec();
		padded.resize(params_size as usize, 0);
		queue.write_buffer(&buffers.params, 0, &padded);

		let source_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
			label: Some("purple effect source"),
			layout: &inner.source_layout,
			entries: &[
				wgpu::BindGroupEntry {
					binding: 0,
					resource: wgpu::BindingResource::TextureView(source.view()),
				},
				wgpu::BindGroupEntry {
					binding: 1,
					resource: wgpu::BindingResource::Sampler(&inner.sampler),
				},
				wgpu::BindGroupEntry {
					binding: 2,
					resource: buffers.builtin.as_entire_binding(),
				},
			],
		});
		let params_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
			label: Some("purple effect params"),
			layout: &inner.params_layout,
			entries: &[wgpu::BindGroupEntry {
				binding: 0,
				resource: buffers.params.as_entire_binding(),
			}],
		});

		let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
			label: Some("purple effect"),
			color_attachments: &[Some(wgpu::RenderPassColorAttachment {
				view: target.view(),
				depth_slice: None,
				resolve_target: None,
				ops: wgpu::Operations {
					// Beyond `target_size` the texture holds nothing in use.
					load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
					store: wgpu::StoreOp::Store,
				},
			})],
			depth_stencil_attachment: None,
			timestamp_writes: None,
			occlusion_query_set: None,
			multiview_mask: None,
		});
		// The full-screen triangle (and so `uv`) spans just the part in use.
		let (width, height) = (target_size.width, target_size.height);
		pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
		pass.set_scissor_rect(0, 0, width, height);
		pass.set_pipeline(&inner.pipeline);
		pass.set_bind_group(0, &source_group, &[]);
		pass.set_bind_group(1, &params_group, &[]);
		pass.draw(0..3, 0..1);
	}
}

/// Parse and validate with naga up front, so mistakes come back as an
/// error message instead of a wgpu panic.
fn validate(source: &str) -> Result<()> {
	let module = naga::front::wgsl::parse_str(source).map_err(|e| Error::Shader(e.emit_to_string(source)))?;
	naga::valid::Validator::new(
		naga::valid::ValidationFlags::all(),
		naga::valid::Capabilities::default(),
	)
	.validate(&module)
	.map_err(|e| Error::Shader(e.emit_to_string(source)))?;
	let has_effect = module
		.functions
		.iter()
		.any(|(_, f)| f.name.as_deref() == Some("effect"));
	if !has_effect {
		return Err(Error::Shader(
			"the effect source must define `fn effect(uv: vec2f, pixel: vec2f) -> vec4f`".into(),
		));
	}
	Ok(())
}
