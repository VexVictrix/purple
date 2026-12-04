//! Effect layers: groups with effects, rendered into textures of their own
//! before the main render, innermost first.

use std::collections::HashMap;

use vello_gpu::kurbo::{self, Affine, Rect};
use vello_gpu::{ClearSettings, RenderOptions, RenderTarget, Scene as VelloScene, TargetInit};

use crate::Result;
use crate::color::Color;
use crate::gpu::{CoreState, Gpu, Texture, TexturePool};
use crate::math::Dimensions;
use crate::scene::{Node, Scene};
use crate::shader::EffectPlace;

/// A rendered effect layer: its texture (effects applied) and where it goes
/// on the canvas, in pixels.
pub(crate) struct LayerOut {
	pub(crate) texture: Texture,
	pub(crate) rect: Rect,
}

/// By the slot of the effect group.
pub(crate) type Layers = HashMap<u32, LayerOut>;

/// Where a render goes, in canvas pixels.
#[derive(Clone, Copy)]
pub(crate) struct Area {
	/// What's redrawn.
	pub(crate) clip: Rect,
	/// All that can be seen, which global effects cover.
	pub(crate) canvas: Rect,
}

/// Render every visible effect group of `scene` that reaches into
/// `area.clip`, each into a texture from `pool`. Submits as it goes:
/// vello needs each render submitted before the next.
pub(crate) fn render_layers(
	scene: &Scene,
	view: Affine,
	area: Area,
	gpu: &Gpu,
	core: &mut CoreState,
	pool: &mut TexturePool,
	scratch: &mut Option<VelloScene>,
) -> Result<Layers> {
	let mut pass = Pass {
		scene,
		gpu,
		core,
		pool,
		scratch,
		layers: Layers::new(),
	};
	pass.walk(0, view, area.clip, area.canvas)?;
	Ok(pass.layers)
}

struct Pass<'a> {
	scene: &'a Scene,
	gpu: &'a Gpu,
	core: &'a mut CoreState,
	pool: &'a mut TexturePool,
	scratch: &'a mut Option<VelloScene>,
	layers: Layers,
}

impl Pass<'_> {
	/// Find effect groups under `index`; `parent` maps its parent's
	/// coordinates to canvas pixels, only what reaches `clip` matters, and
	/// nothing outside `visible` can be seen.
	fn walk(&mut self, index: u32, parent: Affine, clip: Rect, visible: Rect) -> Result<()> {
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
				self.walk(child, transform, clip, visible)?;
			}
			return Ok(());
		}

		// What the layer must hold: its content where it can be seen, plus
		// what the effects read around that.
		let margin = group.effect_margin();
		let Some(content) = self.content_bounds(index, transform) else {
			return Ok(());
		};
		let wanted = if margin.is_finite() {
			content.inflate(margin, margin).intersect(clip.inflate(margin, margin))
		} else {
			// Reads and writes anywhere: all that can be seen.
			visible
		};
		let max = self.gpu.max_texture_size().min(u16::MAX as u32) as f64;
		let mut area = wanted.expand();
		area.x1 = area.x1.min(area.x0 + max);
		area.y1 = area.y1.min(area.y0 + max);
		if !(area.width() >= 1.0 && area.height() >= 1.0) {
			return Ok(());
		}

		// Inner effect groups first: this one draws their results.
		for &child in &entry.children {
			self.walk(child, transform, area, area)?;
		}
		let size = Dimensions::new(area.width() as u32, area.height() as u32);
		// Content goes into the first; effects alternate between the two.
		let mut textures = vec![self.pool.take(self.gpu, size)?, self.pool.take(self.gpu, size)?];

		let scratch = self.scratch.get_or_insert_with(|| VelloScene::new(size.width as u16, size.height as u16));
		scratch.reset_and_resize(size.width as u16, size.height as u16);
		let origin = kurbo::Vec2::new(area.x0, area.y0);
		super::vello::encode_layer(
			self.scene,
			scratch,
			&mut self.core.resources,
			index,
			transform,
			origin,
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
			layer_origin: [area.x0 as f32, area.y0 as f32],
			scale: transform.determinant().abs().sqrt() as f32,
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
		self.layers.insert(
			index,
			LayerOut {
				texture: textures.swap_remove(current),
				rect: area,
			},
		);
		Ok(())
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
