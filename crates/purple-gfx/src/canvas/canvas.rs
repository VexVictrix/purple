use std::sync::{Arc, MutexGuard, Weak};

use vello_gpu::kurbo;
use vello_gpu::{ClearSettings, RectU16, RenderOptions, RenderTarget, Scene as VelloScene, TargetInit};

use crate::Result;
use crate::color::Color;
use crate::gpu::Texture;
use crate::gpu::{CoreState, Gpu, SharedCore};
use crate::math::{Affine, Dimensions};
use crate::scene::{Region, Scene};
use crate::render::{LayerArea, LayerState};
use crate::shader::{CustomPass, Effect, EffectParams, EffectPlace};

/// Canvas textures are allocated in steps of this many pixels, so resizing
/// (e.g. dragging a window edge) rarely needs a new texture.
const SIZE_STEP: u32 = 256;

/// Pixels that [`Scene`]s are rendered into, backed by a GPU texture.
///
/// [`render`](Canvas::render) draws a scene, through the canvas's
/// [view](Canvas::set_view) (scene units to pixels), over its
/// [background](Canvas::set_background). Effects and custom passes work on
/// the pixels afterwards. The pixels stay until the next render, resize or
/// [`clear`](Canvas::clear), so the texture can be drawn elsewhere (an
/// [`Image`](crate::scene::Image) node) any number of times.
///
/// Rendering the same scene again redraws only what changed since (its
/// [damage](Scene::damage_since)): the rest of the pixels are kept. A
/// change of scene, view or size, anything else that touched the pixels
/// (effects, clears), a missing background, or a scene that doesn't track
/// damage means a full redraw.
///
/// ```no_run
/// use purple_gfx::prelude::*;
///
/// # fn main() -> purple_gfx::Result<()> {
/// let gpu = Gpu::new_blocking()?;
/// let mut canvas = gpu.create_canvas(256, 256)?;
/// let mut scene = Scene::new();
/// scene.add(scene.root(), Path::fill(&circle(128.0, 128.0, 64.0), Color::RED));
/// canvas.set_background(Color::WHITE);
/// canvas.render(&scene)?;
/// # Ok(())
/// # }
/// ```
pub struct Canvas {
	texture: Texture,
	/// Reused between renders; empty outside of one.
	encoding: VelloScene,
	/// What a render starts from: this color, or the existing pixels.
	background: Option<Color>,
	/// Scene units to pixels.
	view: Affine,
	/// Counts renders, clears, effects, custom passes and resizes.
	draws: u64,
	/// What the pixels show, if they show a scene render: what the next
	/// render's damage is relative to.
	last: Option<LastRender>,
	/// Copy of the canvas used by in-place effects; made on first use.
	scratch: Option<Texture>,
	/// Groups with effects: their textures, kept between renders.
	pub(crate) layers: LayerState,
	/// While [exporting](Canvas::export): the tile being rendered.
	tile: Option<Tile>,
	/// The renderer this canvas draws with (see [`RenderCore`](crate::gpu::RenderCore)).
	core: SharedCore,
}

impl Canvas {
	pub(crate) fn new(gpu: &Gpu, core: SharedCore, size: Dimensions<u32>) -> Result<Self> {
		let texture = Texture::new(gpu, size, wgpu::TextureUsages::RENDER_ATTACHMENT)?;
		// wgpu zero-initializes textures, so a new canvas is already transparent.
		Ok(Self {
			encoding: VelloScene::new(size.width as u16, size.height as u16),
			texture,
			background: Some(Color::TRANSPARENT),
			view: Affine::IDENTITY,
			draws: 0,
			last: None,
			scratch: None,
			layers: LayerState::default(),
			tile: None,
			core,
		})
	}


	/// Change the size. The pixels are discarded (the canvas becomes
	/// transparent). Does nothing if the size is unchanged.
	///
	/// The texture is only reallocated when the new size doesn't fit it, or
	/// fits it with a lot to spare; otherwise the canvas just uses less or
	/// more of it (see [`Texture::extent`]).
	pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
		let size = Dimensions::new(width, height);
		if size == self.size() {
			return Ok(());
		}
		let gpu = self.texture.gpu().clone();
		gpu.check_size(size)?;
		let extent = self.texture.extent();
		let fits = width <= extent.width && height <= extent.height;
		let wasteful = (width as u64 * height as u64) * 4 < extent.width as u64 * extent.height as u64;
		self.texture = if fits && !wasteful {
			self.texture.with_size(size)
		} else {
			let max = gpu.device().limits().max_texture_dimension_2d;
			let step = |v: u32| v.next_multiple_of(SIZE_STEP).min(max);
			let extent = Dimensions::new(step(width), step(height));
			Texture::new(&gpu, extent, wgpu::TextureUsages::RENDER_ATTACHMENT)?.with_size(size)
		};
		self.encoding.reset_and_resize(width as u16, height as u16);
		// The reused part still holds old pixels.
		self.clear(Color::TRANSPARENT)
	}

	pub fn size(&self) -> Dimensions<u32> {
		self.texture.size()
	}

	pub fn width(&self) -> u32 {
		self.texture.width()
	}

	pub fn height(&self) -> u32 {
		self.texture.height()
	}

	/// The texture this canvas renders into.
	pub fn texture(&self) -> &Texture {
		&self.texture
	}

	/// What [`render`](Self::render) starts from: `Some(color)` fills the
	/// canvas first (transparent by default), `None` draws over the pixels
	/// already there.
	pub fn set_background(&mut self, background: impl Into<Option<Color>>) {
		self.background = background.into();
	}

	pub fn background(&self) -> Option<Color> {
		self.background
	}

	/// Map scene units to this canvas's pixels (identity by default: one
	/// unit per pixel). Include the display's scale factor here to draw in
	/// logical units.
	pub fn set_view(&mut self, view: Affine) {
		self.view = view;
	}

	pub fn view(&self) -> Affine {
		self.view
	}

	/// Counts everything that changed the pixels (renders, clears, effects,
	/// custom passes, resizes): if it didn't change, neither did they.
	pub fn draw_count(&self) -> u64 {
		self.draws
	}

	/// Fill the canvas with `color` now.
	pub fn clear(&mut self, color: impl Into<Color>) -> Result<()> {
		let color: Color = color.into();
		let [r, g, b, a] = color.premultiplied().map(|c| c as f64 / 255.0);
		let gpu = self.texture.gpu();
		let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple canvas clear"),
		});
		let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
			label: Some("purple canvas clear"),
			color_attachments: &[Some(wgpu::RenderPassColorAttachment {
				view: self.texture.view(),
				depth_slice: None,
				resolve_target: None,
				ops: wgpu::Operations {
					load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
					store: wgpu::StoreOp::Store,
				},
			})],
			depth_stencil_attachment: None,
			timestamp_writes: None,
			occlusion_query_set: None,
			multiview_mask: None,
		});
		gpu.submit([encoder.finish()]);
		self.draws += 1;
		Ok(())
	}

	/// Draw `scene`, redrawing only what changed since this canvas last
	/// rendered it (see the [type docs](Canvas)). Returns what was redrawn,
	/// in pixels; empty if nothing changed (nothing is sent to the GPU then).
	pub fn render(&mut self, scene: &Scene) -> Result<Region> {
		self.submit_then(Some(scene), false, |_| {})
	}

	/// Draw all of `scene`, whatever changed.
	pub fn render_full(&mut self, scene: &Scene) -> Result<Region> {
		self.submit_then(Some(scene), true, |_| {})
	}

	/// What [`render`](Self::render) would redraw now, without rendering.
	pub fn pending_damage(&self, scene: &Scene) -> Region {
		self.damage(scene, false)
	}

	/// Render `scene` (if any), then record `then` into the same command
	/// buffer, so both go to the GPU in one submit.
	/// For purple-app's windows; not public API.
	#[doc(hidden)]
	pub fn render_then(
		&mut self,
		scene: Option<&Scene>,
		then: impl FnOnce(&mut wgpu::CommandEncoder),
	) -> Result<Region> {
		self.submit_then(scene, false, then)
	}

	/// Render `scene` at `width` × `height` pixels, through this canvas's
	/// view and over its background (transparent if it has none), and read
	/// it back. An image bigger than the canvas is rendered tile by tile
	/// through it, so it can be bigger than the largest texture; effects on
	/// groups come out the same as in one piece.
	///
	/// The canvas is left showing the last tile.
	pub async fn export(&mut self, scene: &Scene, width: u32, height: u32) -> Result<super::PixelBuffer> {
		let tile = self.size();
		let image = kurbo::Rect::new(0.0, 0.0, width as f64, height as f64);
		let background = self.background;
		self.background.get_or_insert(Color::TRANSPARENT);
		let mut data = vec![0u8; width as usize * height as usize * 4];
		let mut result = Ok(());
		'tiles: for y in (0..height).step_by(tile.height as usize) {
			for x in (0..width).step_by(tile.width as usize) {
				self.tile = Some(Tile {
					origin: kurbo::Vec2::new(x as f64, y as f64),
					image,
				});
				let rendered = self.submit_then(Some(scene), true, |_| {});
				self.tile = None;
				if let Err(e) = rendered {
					result = Err(e);
					break 'tiles;
				}
				let pixels = match self.read_pixels().await {
					Ok(pixels) => pixels,
					Err(e) => {
						result = Err(e);
						break 'tiles;
					}
				};
				let w = tile.width.min(width - x) as usize;
				for row in 0..tile.height.min(height - y) {
					let start = ((y + row) as usize * width as usize + x as usize) * 4;
					data[start..start + w * 4].copy_from_slice(&pixels.row(row)[..w * 4]);
				}
			}
		}
		self.background = background;
		// The pixels are a tile's, not a render of the canvas.
		self.last = None;
		self.draws += 1;
		result?;
		super::PixelBuffer::from_vec(width, height, data)
	}

	/// What a render of `scene` must redraw, clipped to the canvas.
	fn damage(&self, scene: &Scene, full: bool) -> Region {
		let size = self.size();
		let since = self.last.as_ref().filter(|last| {
			!full
				&& self.tile.is_none()
				&& self.background.is_some()
				&& last.draws == self.draws
				&& last.view == self.view
				&& last.scene.upgrade().is_some_and(|token| Arc::ptr_eq(&token, scene.token()))
		});
		match since.and_then(|last| scene.damage_since(last.version, self.view)) {
			Some(mut region) => {
				// Cached effect layers under invalidated rects change as a whole.
				for rect in self.layers.pending_damage(scene, self.view.0) {
					region.add(rect);
				}
				region.clip(size);
				region
			}
			None => Region::full(size),
		}
	}

	fn submit_then(
		&mut self,
		scene: Option<&Scene>,
		full: bool,
		then: impl FnOnce(&mut wgpu::CommandEncoder),
	) -> Result<Region> {
		let gpu = self.texture.gpu().clone();
		let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple canvas"),
		});
		let damage = scene.map(|scene| self.damage(scene, full)).unwrap_or_default();
		let Some(scene) = scene.filter(|_| !damage.is_empty()) else {
			then(&mut encoder);
			gpu.submit([encoder.finish()]);
			if let (Some(scene), Some(last)) = (scene, &mut self.last) {
				// Nothing changed: the pixels show this version too.
				last.version = scene.version();
			}
			return Ok(damage);
		};
		let partial = !damage.covers(self.size());
		let rects: Vec<RectU16> = if partial {
			damage
				.rects()
				.iter()
				.map(|r| RectU16 {
					x0: r.x0 as u16,
					y0: r.y0 as u16,
					x1: r.x1 as u16,
					y1: r.y1 as u16,
				})
				.collect()
		} else {
			Vec::new()
		};
		let mut options = RenderOptions::default();
		options.target_init = match self.background {
			// Partial renders always have a background (see `damage`).
			Some(color) if partial => TargetInit::Clear(ClearSettings::Rects {
				color: color.into(),
				rects: &rects,
			}),
			Some(color) => TargetInit::Clear(ClearSettings::Viewport { color: color.into() }),
			None => TargetInit::SrcOver,
		};
		let result = {
			let mut core = lock(&self.core);
			let core = &mut *core;
			let only = partial.then_some(&damage);
			// Canvas pixels (the whole image's, for a tile) and the target's.
			let size = self.texture.size();
			let target = kurbo::Rect::new(0.0, 0.0, size.width as f64, size.height as f64);
			let (origin, visible) = match &self.tile {
				Some(tile) => (tile.origin, tile.image),
				None => (kurbo::Vec2::ZERO, target),
			};
			let clip = only.and_then(Region::bounds).unwrap_or(target) + origin;
			self.layers.prepare(scene, self.view.0);
			let layers = crate::render::render_layers(
				scene,
				self.view.0,
				LayerArea { clip, visible },
				&gpu,
				core,
				&mut self.layers,
			);
			// If a layer fails, the rest still renders (without that group).
			let (layers, layer_error) = match layers {
				Ok(layers) => (layers, None),
				Err(e) => (Default::default(), Some(e)),
			};
			crate::render::encode(
				scene,
				&mut self.encoding,
				&mut core.resources,
				self.view.0,
				kurbo::Affine::translate(-origin),
				only,
				&layers,
			);
			let bindings = gpu.read_bindings();
			let result = core.renderer.render(
				&self.encoding,
				&mut core.resources,
				&mut encoder,
				RenderTarget {
					view: self.texture.view(),
					depth_view: None,
				},
				&bindings,
				options,
			);
			drop(bindings);
			then(&mut encoder);
			// vello requires the encoder be submitted before the next render.
			gpu.submit([encoder.finish()]);
			match layer_error {
				Some(e) => Err(e),
				None => result.map_err(Into::into),
			}
		};
		self.encoding.reset();
		self.layers.finish();
		self.draws += 1;
		self.last = Some(LastRender {
			scene: Arc::downgrade(scene.token()),
			version: scene.version(),
			view: self.view,
			draws: self.draws,
		});
		result?;
		Ok(damage)
	}

	/// Run `effect` over this canvas in place: it reads the current
	/// pixels and replaces them.
	///
	/// `params` fills the effect's `@group(1) @binding(0)` uniform (padded
	/// to 16 bytes): a `#[derive(ShaderParams)]` struct (laid out for you, see
	/// [`ShaderParams`](crate::shader::ShaderParams)), raw bytes laid out by
	/// WGSL's uniform rules, or `&[]` if the effect has none.
	pub fn apply_effect<P: EffectParams + ?Sized>(&mut self, effect: &Effect, params: &P) -> Result<()> {
		self.draws += 1;
		let size = self.size();
		let extent = self.texture.extent();
		if self.scratch.as_ref().is_none_or(|s| s.extent() != extent) {
			self.scratch = Some(Texture::new(self.texture.gpu(), extent, wgpu::TextureUsages::empty())?);
		}
		let scratch = self.scratch.as_ref().unwrap().with_size(size);
		let gpu = self.texture.gpu();
		let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple effect"),
		});
		encoder.copy_texture_to_texture(
			self.texture.wgpu_texture().as_image_copy(),
			scratch.wgpu_texture().as_image_copy(),
			wgpu::Extent3d {
				width: size.width,
				height: size.height,
				depth_or_array_layers: 1,
			},
		);
		effect.encode(&mut encoder, &scratch, &self.texture, &params.effect_bytes(), EffectPlace::default());
		gpu.submit([encoder.finish()]);
		Ok(())
	}

	/// Run `effect` reading `source` (any size; `uv` spans it) and replace
	/// this canvas's pixels with the result.
	pub fn draw_effect<P: EffectParams + ?Sized>(
		&mut self,
		effect: &Effect,
		source: &Texture,
		params: &P,
	) -> Result<()> {
		if source.id() == self.texture.id() {
			return self.apply_effect(effect, params);
		}
		self.draws += 1;
		let gpu = self.texture.gpu();
		let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple effect"),
		});
		effect.encode(&mut encoder, source, &self.texture, &params.effect_bytes(), EffectPlace::default());
		gpu.submit([encoder.finish()]);
		Ok(())
	}

	/// Record your own wgpu commands into this canvas's texture, in order
	/// after everything drawn so far.
	pub fn custom_pass(&mut self, f: impl FnOnce(&mut CustomPass)) -> Result<()> {
		self.draws += 1;
		let gpu = self.texture.gpu().clone();
		let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple custom pass"),
		});
		f(&mut CustomPass {
			gpu: &gpu,
			encoder: &mut encoder,
			target: self.texture.view(),
			size: self.size(),
		});
		gpu.submit([encoder.finish()]);
		Ok(())
	}

	/// Copy the pixels back to the CPU. Slow; for screenshots and tests.
	pub async fn read_pixels(&self) -> Result<super::PixelBuffer> {
		self.texture.read_pixels().await
	}
}

fn lock(core: &SharedCore) -> MutexGuard<'_, CoreState> {
	// A panic while rendering leaves nothing half-written that later
	// renders depend on, so poisoning is ignored.
	core.lock().unwrap_or_else(|e| e.into_inner())
}

/// See [`Canvas::tile`].
struct Tile {
	/// The tile's top-left in the image.
	origin: kurbo::Vec2,
	/// The whole image, in its pixels.
	image: kurbo::Rect,
}

/// See [`Canvas::last`].
struct LastRender {
	scene: Weak<()>,
	version: u64,
	view: Affine,
	/// The canvas's draw count right after: if it moved, something else
	/// drew since.
	draws: u64,
}
