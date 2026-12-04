use std::fmt;
use std::sync::Arc;

use wgpu::naga;
use wgpu::util::DeviceExt;

use crate::gpu::Texture;
use crate::gpu::{CANVAS_FORMAT, Gpu};
use crate::{Error, Result};

/// The bindings and helpers effects can use: `source_sample(uv)`,
/// `source_load(pixel)`, `target_size()`, `source_size()`. Appended to
/// plain WGSL effects automatically; WESL users import it from
/// [`WESL_PACKAGE`] as `purple::effect`.
pub const EFFECT_API: &str = include_str!("wgsl/effect_api.wgsl");

/// Entry points appended to every effect; they call the user's `effect`.
const EFFECT_ENTRY: &str = include_str!("wgsl/effect_entry.wgsl");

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
/// purple_gfx::shader::wesl_compiler("shaders")
///     .compile_module(&"package::my_effect".parse().unwrap())
///     .expect("WESL error")
///     .write_artifact("my_effect");
/// // then: Effect::new(&gpu, include_str!(concat!(env!("OUT_DIR"), "/my_effect.wgsl")))
///
/// // or at runtime (native):
/// let wgsl = purple_gfx::shader::wesl_compiler("shaders")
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

/// How far from a pixel an effect reads its source, so purple knows how much
/// around a scene group to render for it, and how far a change spreads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
	/// At most this many pixels away (0: only the pixel itself, like a
	/// color filter; a blur's radius for a blur).
	Local(u32),
	/// Anywhere: the effect sees its whole layer (as far as it is rendered),
	/// and any change in it redraws everything.
	Global,
}

impl Default for Reach {
	fn default() -> Self {
		Self::Local(0)
	}
}

impl Reach {
	/// The margin in pixels; infinite for [`Reach::Global`].
	pub fn margin(self) -> f64 {
		match self {
			Self::Local(margin) => margin as f64,
			Self::Global => f64::INFINITY,
		}
	}
}

/// What [`Effect::encode`] tells the shader about where it runs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EffectPlace {
	pub(crate) layer_origin: [f32; 2],
	pub(crate) scale: f32,
	/// Texture pixels per canvas pixel: below 1 for a layer too big to
	/// render at full size.
	pub(crate) resolution: f32,
}

impl Default for EffectPlace {
	fn default() -> Self {
		Self {
			layer_origin: [0.0; 2],
			scale: 1.0,
			resolution: 1.0,
		}
	}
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
/// filled from the bytes passed to [`Canvas::apply_effect`](crate::canvas::Canvas::apply_effect)
/// or given with [`Group::with_effect`](crate::scene::Group::with_effect).
/// See [`EFFECT_API`] for the helpers available.
///
/// On a scene group, an effect runs on the group's pixels before they are
/// blended into what's below; say how far it reads with
/// [`with_reach`](Self::with_reach).
///
/// Cheap to clone.
#[derive(Clone)]
pub struct Effect {
	inner: Arc<EffectInner>,
	reach: Reach,
}

impl fmt::Debug for Effect {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("Effect")
			.field("id", &self.id())
			.field("reach", &self.reach)
			.finish()
	}
}

struct EffectInner {
	gpu: Gpu,
	pipeline: wgpu::RenderPipeline,
	source_layout: wgpu::BindGroupLayout,
	params_layout: wgpu::BindGroupLayout,
	sampler: wgpu::Sampler,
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
			}),
			reach: Reach::default(),
		})
	}

	/// The same effect, reading as far as `reach` (see [`Reach`]).
	pub fn with_reach(mut self, reach: Reach) -> Self {
		self.reach = reach;
		self
	}

	pub fn reach(&self) -> Reach {
		self.reach
	}

	/// Tells effects apart (clones are the same effect).
	pub(crate) fn id(&self) -> usize {
		Arc::as_ptr(&self.inner) as usize
	}

	/// Record the effect: read `source`, overwrite every pixel of `target`.
	/// Both may be allocated larger than their size; only their top-left
	/// [`Texture::size`] is read or written.
	pub(crate) fn encode(
		&self,
		encoder: &mut wgpu::CommandEncoder,
		source: &Texture,
		target: &Texture,
		params: &[u8],
		place: EffectPlace,
	) {
		let inner = &*self.inner;
		let device = inner.gpu.device();

		// Fresh buffers each time: one effect may run several times before
		// a submit (on several groups), each with its own values.
		let (source_size, target_size) = (source.size(), target.size());
		let builtin: Vec<u8> = [
			target_size.width as f32,
			target_size.height as f32,
			source_size.width as f32,
			source_size.height as f32,
			place.layer_origin[0],
			place.layer_origin[1],
			place.scale,
			place.resolution,
		]
		.iter()
		.flat_map(|v| v.to_le_bytes())
		.collect();
		let mut padded = params.to_vec();
		padded.resize(params.len().max(16).div_ceil(16) * 16, 0);
		let uniform = |label, contents: &[u8]| {
			device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
				label: Some(label),
				contents,
				usage: wgpu::BufferUsages::UNIFORM,
			})
		};
		let builtin = uniform("purple effect builtins", &builtin);
		let params = uniform("purple effect params", &padded);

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
					resource: builtin.as_entire_binding(),
				},
			],
		});
		let params_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
			label: Some("purple effect params"),
			layout: &inner.params_layout,
			entries: &[wgpu::BindGroupEntry {
				binding: 0,
				resource: params.as_entire_binding(),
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
