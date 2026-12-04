//! Effect layers: groups with effects, rendered into textures of their own
//! before the main render, innermost first, and kept between renders while
//! nothing in them changes.

use std::collections::HashMap;
use std::sync::Weak;

use vello_gpu::kurbo::{Affine, Rect};
use vello_gpu::{ClearSettings, RenderOptions, RenderTarget, Scene as VelloScene, TargetInit};

use crate::Result;
use crate::color::Color;
use crate::gpu::{CoreState, Gpu, Texture, TexturePool};
use crate::math::Dimensions;
use crate::scene::{Node, Scene};
use crate::shader::EffectPlace;

/// A cached layer not used for this many renders is dropped.
const IDLE_RENDERS: u64 = 60;

/// A layer re-rendered this many renders in a row is changing all the time:
/// it then covers only what each render needs, and isn't cached.
const CHANGING: u32 = 2;

/// A rendered effect layer: its texture (effects applied) and where it goes,
/// in canvas pixels.
pub(crate) struct LayerOut {
	pub(crate) texture: Texture,
	pub(crate) rect: Rect,
	/// Texture pixels per canvas pixel (below 1 if it was too big).
	pub(crate) resolution: f64,
}

/// By the slot of the effect group.
pub(crate) type Layers = HashMap<u32, LayerOut>;

/// Where a render goes, in canvas pixels. (For a tiled render, "canvas"
/// means the whole image, and each tile is a canvas render of part of it.)
#[derive(Clone, Copy)]
pub(crate) struct Area {
	/// What's redrawn.
	pub(crate) clip: Rect,
	/// All that can be seen, which global effects and cached layers cover.
	pub(crate) visible: Rect,
}

/// A canvas's effect layer state, kept between renders.
#[derive(Default)]
pub(crate) struct LayerState {
	pool: TexturePool,
	cache: Cache,
	/// Encoding for layer contents; made on first use.
	scratch: Option<VelloScene>,
	/// Whether a layer too big for a texture has been warned about.
	warned: bool,
	/// Layers bigger than this are rendered at reduced resolution (the
	/// GPU's max texture size if unset). For tests.
	#[cfg(test)]
	pub(crate) max_size: Option<u32>,
}

#[derive(Default)]
struct Cache {
	/// The scene the entries are of, and its version at the last render.
	scene: Weak<()>,
	version: u64,
	entries: HashMap<u32, Cached>,
	renders: u64,
}

/// A layer as last rendered.
struct Cached {
	/// The group it is of, and the version of its subtree then.
	generation: u32,
	subtree: u64,
	/// The group's content to canvas pixels.
	transform: Affine,
	area: Rect,
	resolution: f64,
	/// `None` if it covered only part of `area`'s worth (see [`CHANGING`]).
	texture: Option<Texture>,
	/// The render it was last rendered or used in.
	rendered: u64,
	used: u64,
	/// Renders in a row it was re-rendered in.
	in_a_row: u32,
}

impl LayerState {
	/// Get ready to render `scene` through `view`: drop cached layers of
	/// another scene, or under what was [invalidated](Scene::invalidate)
	/// since the last render. Returns the canvas rects of the layers
	/// dropped for invalidations: they change as a whole, so they're damage.
	pub(crate) fn prepare(&mut self, scene: &Scene, view: Affine) -> Vec<Rect> {
		let stale = self.stale(scene, view);
		let cache = &mut self.cache;
		cache.renders += 1;
		match stale {
			Stale::Scene => {
				for (_, entry) in cache.entries.drain() {
					self.pool.give_back_opt(entry.texture);
				}
				cache.scene = std::sync::Arc::downgrade(scene.token());
				cache.version = scene.version();
				Vec::new()
			}
			Stale::Layers(indices) => {
				cache.version = scene.version();
				indices
					.into_iter()
					.filter_map(|i| {
						let entry = cache.entries.remove(&i)?;
						self.pool.give_back_opt(entry.texture);
						Some(entry.area)
					})
					.collect()
			}
		}
	}

	/// What [`prepare`](Self::prepare) would add to the damage, without changing anything.
	pub(crate) fn pending_damage(&self, scene: &Scene, view: Affine) -> Vec<Rect> {
		match self.stale(scene, view) {
			Stale::Scene => Vec::new(),
			Stale::Layers(indices) => indices
				.iter()
				.filter_map(|i| self.cache.entries.get(i).map(|e| e.area))
				.collect(),
		}
	}

	fn stale(&self, scene: &Scene, view: Affine) -> Stale {
		let cache = &self.cache;
		if !cache.scene.upgrade().is_some_and(|t| std::sync::Arc::ptr_eq(&t, scene.token())) {
			return Stale::Scene;
		}
		let Some(rects) = scene.invalidated_since(cache.version) else {
			return Stale::Layers(cache.entries.keys().copied().collect());
		};
		let rects: Vec<Rect> = rects.map(|r| view.transform_rect_bbox(r).inflate(1.0, 1.0)).collect();
		if rects.is_empty() {
			return Stale::Layers(Vec::new());
		}
		Stale::Layers(
			cache
				.entries
				.iter()
				.filter(|(_, e)| rects.iter().any(|r| overlaps(r, &e.area)))
				.map(|(&i, _)| i)
				.collect(),
		)
	}

	/// After a render is submitted: recycle textures, drop idle layers. Call
	/// it outside of rendering (dropping a texture takes the bindings lock).
	pub(crate) fn finish(&mut self) {
		let now = self.cache.renders;
		let pool = &mut self.pool;
		self.cache.entries.retain(|_, e| {
			let keep = now - e.used.max(e.rendered) <= IDLE_RENDERS;
			if !keep {
				pool.give_back_opt(e.texture.take());
			}
			keep
		});
		self.pool.finish();
	}
}

enum Stale {
	/// Another scene: nothing cached is of use.
	Scene,
	/// These layers (by slot).
	Layers(Vec<u32>),
}

impl TexturePool {
	fn give_back_opt(&mut self, texture: Option<Texture>) {
		if let Some(texture) = texture {
			self.give_back(texture);
		}
	}
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
	a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

/// Render every visible effect group of `scene` that reaches into
/// `area.clip`, each into a texture, or reuse it from the last render.
/// Submits as it goes: vello needs each render submitted before the next.
/// Call [`LayerState::prepare`] first.
pub(crate) fn render_layers(
	scene: &Scene,
	view: Affine,
	area: Area,
	gpu: &Gpu,
	core: &mut CoreState,
	state: &mut LayerState,
) -> Result<Layers> {
	#[cfg(test)]
	let max = state.max_size.unwrap_or(gpu.max_texture_size());
	#[cfg(not(test))]
	let max = gpu.max_texture_size();
	let mut pass = Pass {
		scene,
		gpu,
		core,
		state,
		max: max as f64,
		layers: Layers::new(),
	};
	pass.walk(0, view, area)?;
	Ok(pass.layers)
}

struct Pass<'a> {
	scene: &'a Scene,
	gpu: &'a Gpu,
	core: &'a mut CoreState,
	state: &'a mut LayerState,
	/// The largest texture side.
	max: f64,
	layers: Layers,
}

impl Pass<'_> {
	/// Find effect groups under `index`; `parent` maps its parent's
	/// coordinates to canvas pixels.
	fn walk(&mut self, index: u32, parent: Affine, area: Area) -> Result<()> {
		let entry = self.scene.entry_at(index);
		let Node::Group(group) = &entry.node else {
			return Ok(());
		};
		if !group.visible {
			return Ok(());
		}
		let transform = parent * group.transform.0;
		if group.effects.is_empty() {
			for &child in &entry.children {
				self.walk(child, transform, area)?;
			}
			return Ok(());
		}

		// What the layer can hold: its content where it can be seen, plus
		// what the effects read around that. A global effect reads and
		// writes everywhere.
		let margin = group.effect_margin();
		let Some(content) = self.content_bounds(index, transform) else {
			return Ok(());
		};
		let within = |r: Rect| {
			if margin.is_finite() {
				content.inflate(margin, margin).intersect(r.inflate(margin, margin)).expand()
			} else {
				r.expand()
			}
		};
		let (full, needed) = (within(area.visible), within(area.clip));
		if !(needed.width() >= 1.0 && needed.height() >= 1.0) {
			return Ok(()); // can't be seen in what's redrawn
		}

		// The last render's, if nothing changed.
		let (generation, subtree) = (self.scene.generation_at(index), entry.subtree);
		let now = self.state.cache.renders;
		let previous = self.state.cache.entries.get_mut(&index).filter(|c| c.generation == generation);
		if let Some(cached) = &previous
			&& let Some(texture) = &cached.texture
			&& cached.subtree == subtree
			&& cached.transform == transform
			&& cached.area == full
		{
			self.layers.insert(
				index,
				LayerOut {
					texture: texture.clone(),
					rect: full,
					resolution: cached.resolution,
				},
			);
			previous.expect("matched above").used = now;
			return Ok(());
		}
		let in_a_row = match &previous {
			Some(c) if c.rendered + 1 == now => c.in_a_row + 1,
			_ => 1,
		};

		// All of it, to keep, unless it changes all the time or doesn't fit.
		let fits = |r: Rect| r.width() <= self.max && r.height() <= self.max;
		let rect = if in_a_row >= CHANGING || !fits(full) { needed } else { full };
		let keep = rect == full;
		let resolution = if fits(rect) {
			1.0
		} else {
			if !self.state.warned {
				self.state.warned = true;
				crosslog::prelude::warn!(
					"purple: an effect layer of {}x{} pixels is bigger than the largest texture ({}); \
					 it renders at reduced resolution",
					rect.width(),
					rect.height(),
					self.max
				);
			}
			(self.max / rect.width()).min(self.max / rect.height())
		};
		let size = Dimensions::new(
			((rect.width() * resolution).ceil() as u32).clamp(1, self.max as u32),
			((rect.height() * resolution).ceil() as u32).clamp(1, self.max as u32),
		);

		// Inner effect groups first: this one draws their results.
		let inner = Area {
			clip: rect,
			visible: rect,
		};
		for &child in &entry.children {
			self.walk(child, transform, inner)?;
		}
		let texture = self.render(index, transform, rect, resolution, size)?;

		let state = &mut *self.state;
		if keep {
			state.pool.keep(&texture);
		}
		let old = state.cache.entries.insert(
			index,
			Cached {
				generation,
				subtree,
				transform,
				area: rect,
				resolution,
				texture: keep.then(|| texture.clone()),
				rendered: now,
				used: now,
				in_a_row,
			},
		);
		state.pool.give_back_opt(old.and_then(|o| o.texture));
		self.layers.insert(
			index,
			LayerOut {
				texture,
				rect,
				resolution,
			},
		);
		Ok(())
	}

	/// Render group `index`'s children (`transform` to canvas pixels) and
	/// its effects into a pool texture of `size`, covering `rect`.
	fn render(
		&mut self,
		index: u32,
		transform: Affine,
		rect: Rect,
		resolution: f64,
		size: Dimensions<u32>,
	) -> Result<Texture> {
		let Node::Group(group) = &self.scene.entry_at(index).node else {
			unreachable!("effect layers are groups");
		};
		let state = &mut *self.state;
		// Content goes into the first; effects alternate between the two.
		let mut textures = vec![state.pool.take(self.gpu, size)?, state.pool.take(self.gpu, size)?];

		let scratch = state
			.scratch
			.get_or_insert_with(|| VelloScene::new(size.width as u16, size.height as u16));
		scratch.reset_and_resize(size.width as u16, size.height as u16);
		let to_target = Affine::scale(resolution) * Affine::translate((-rect.x0, -rect.y0));
		super::vello::encode_layer(
			self.scene,
			scratch,
			&mut self.core.resources,
			index,
			transform,
			to_target,
			&self.layers,
		);
		let mut encoder = self.gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple effect layer"),
		});
		let mut options = RenderOptions::default();
		options.target_init = TargetInit::Clear(ClearSettings::Viewport {
			color: Color::TRANSPARENT.into(),
		});
		let bindings = self.gpu.read_bindings();
		let result = self.core.renderer.render(
			scratch,
			&mut self.core.resources,
			&mut encoder,
			RenderTarget {
				view: textures[0].view(),
				depth_view: None,
			},
			&bindings,
			options,
		);
		drop(bindings);
		scratch.reset();

		// Ping-pong the effects between the textures.
		let place = EffectPlace {
			layer_origin: [rect.x0 as f32, rect.y0 as f32],
			scale: (transform.determinant().abs().sqrt() * resolution) as f32,
			resolution: resolution as f32,
		};
		let mut current = 0;
		for effect in &group.effects {
			let next = 1 - current;
			effect
				.effect
				.encode(&mut encoder, &textures[current], &textures[next], &effect.params, place);
			current = next;
		}
		self.gpu.submit([encoder.finish()]);
		result?;
		Ok(textures.swap_remove(current))
	}

	/// The canvas-pixel bounds of effect group `index`'s children through
	/// `transform`, including how far inner effect groups spread them.
	fn content_bounds(&self, index: u32, transform: Affine) -> Option<Rect> {
		self.scene
			.entry_at(index)
			.children
			.iter()
			.filter_map(|&c| self.bounds(c, transform))
			.reduce(|a, b| a.union(b))
	}

	fn bounds(&self, index: u32, parent: Affine) -> Option<Rect> {
		let entry = self.scene.entry_at(index);
		let Node::Group(group) = &entry.node else {
			return entry.node.leaf_bounds(parent);
		};
		if !group.visible {
			return None;
		}
		let transform = parent * group.transform.0;
		let inner = self.content_bounds(index, transform)?;
		let margin = group.effect_margin();
		Some(if margin > 0.0 { inner.inflate(margin, margin) } else { inner })
	}
}

#[cfg(test)]
mod tests {
	use crate::prelude::*;

	const FILL: &str = "fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
		return vec4f(resolution(), source_sample(uv).a, 0.0, 1.0);
	}";

	fn gpu() -> Gpu {
		Gpu::new_blocking().expect("these tests need a GPU adapter")
	}

	fn kept(canvas: &Canvas) -> Vec<bool> {
		let mut kept: Vec<_> = canvas.layers.cache.entries.values().map(|e| e.texture.is_some()).collect();
		kept.sort();
		kept
	}

	#[test]
	fn layers_that_change_every_render_are_not_kept() {
		let gpu = gpu();
		let fill = Effect::new(&gpu, FILL).unwrap();
		let mut scene = Scene::new();
		let g = scene.add(scene.root(), Group::new().with_effect(&fill, &()));
		let r = scene.add(g, Path::fill(&rect(0.0, 0.0, 40.0, 40.0), Color::RED));
		let dot = scene.add(g, Path::fill(&rect(2.0, 2.0, 2.0, 2.0), Color::RED));
		let mut canvas = gpu.create_canvas(64, 64).unwrap();
		canvas.render(&scene).unwrap();
		assert_eq!(kept(&canvas), [true]);
		// A render that leaves it alone.
		scene.add(scene.root(), Path::fill(&rect(50.0, 50.0, 4.0, 4.0), Color::RED));
		canvas.render(&scene).unwrap();
		assert_eq!(kept(&canvas), [true]);
		// A small change: re-rendered whole, and kept, the first time...
		scene[dot].paint = Color::BLUE.into();
		canvas.render(&scene).unwrap();
		assert_eq!(kept(&canvas), [true]);
		// ...then only what's redrawn, while it keeps changing.
		scene[dot].paint = Color::GREEN.into();
		canvas.render(&scene).unwrap();
		assert_eq!(kept(&canvas), [false]);
		// A render that needs all of it keeps it again.
		scene[r].paint = Color::BLUE.into();
		canvas.render(&scene).unwrap();
		assert_eq!(kept(&canvas), [true]);
		// Unused layers are dropped after a while.
		scene[g].visible = false;
		for _ in 0..=super::IDLE_RENDERS {
			canvas.render_full(&scene).unwrap();
		}
		assert_eq!(kept(&canvas), [] as [bool; 0]);
	}

	#[test]
	fn too_big_layers_render_at_reduced_resolution() {
		let gpu = gpu();
		let global = Effect::new(&gpu, FILL).unwrap().with_reach(Reach::Global);
		let mut scene = Scene::new();
		let g = scene.add(scene.root(), Group::new().with_effect(&global, &()));
		scene.add(g, Path::fill(&rect(0.0, 0.0, 32.0, 64.0), Color::RED));
		let mut canvas = gpu.create_canvas(64, 64).unwrap();
		canvas.set_background(Color::BLACK);
		canvas.layers.max_size = Some(32);
		canvas.render(&scene).unwrap();
		let px = pollster::block_on(canvas.read_pixels()).unwrap();
		// Half resolution, scaled back up to cover the canvas.
		let [r, g, ..] = px.pixel(8, 32).unwrap();
		assert!((r as i32 - 128).abs() <= 2 && g == 255, "{r},{g}");
		let [r, g, ..] = px.pixel(56, 32).unwrap();
		assert!((r as i32 - 128).abs() <= 2 && g == 0, "{r},{g}");
		assert!(canvas.layers.warned);
	}
}
