// purple effect API: the bindings and helpers an effect can use.
//
// Plain WGSL effects get this appended automatically. With WESL, import it
// instead (purple's `wesl` feature provides the package):
//     import purple::effect::{source_sample, target_size};
//
// Colors are premultiplied, sRGB-encoded RGBA, like every purple canvas.

struct PurpleEffect {
	target_size: vec2f,
	source_size: vec2f,
	layer_origin: vec2f,
	scale: f32,
	resolution: f32,
}

@group(0) @binding(0) var purple_source: texture_2d<f32>;
@group(0) @binding(1) var purple_sampler: sampler;
@group(0) @binding(2) var<uniform> purple: PurpleEffect;

// Filtered read of the source at `uv` (0..1), clamped at the edges.
// The source texture may be allocated larger than `source_size`, so `uv`
// is mapped onto the part in use, half a pixel in from its edges.
fn source_sample(uv: vec2f) -> vec4f {
	let pixel = clamp(uv * purple.source_size, vec2f(0.5), purple.source_size - vec2f(0.5));
	let texture_uv = pixel / vec2f(textureDimensions(purple_source));
	return textureSampleLevel(purple_source, purple_sampler, texture_uv, 0.0);
}

// Exact read of one source pixel, clamped to the source bounds.
fn source_load(pixel: vec2i) -> vec4f {
	let max_pixel = vec2i(purple.source_size) - vec2i(1);
	return textureLoad(purple_source, clamp(pixel, vec2i(0), max_pixel), 0);
}

// Size of the canvas being written, in pixels.
fn target_size() -> vec2f {
	return purple.target_size;
}

// Size of the texture being read, in pixels.
fn source_size() -> vec2f {
	return purple.source_size;
}

// Where the target's top-left pixel is on the canvas, in pixels: zero for a
// whole canvas, the layer's corner for an effect on a scene group.
// `layer_origin() + pixel / resolution()` is a pixel's canvas position.
fn layer_origin() -> vec2f {
	return purple.layer_origin;
}

// Target pixels per scene unit where the effect runs (the canvas view times
// the group's transforms, times `resolution()`; 1 on a whole canvas), to
// size things in scene units.
fn scale() -> f32 {
	return purple.scale;
}

// Target pixels per canvas pixel: 1, unless a scene group's layer was too
// big for a texture and renders at reduced resolution. Multiply distances
// in canvas pixels by it.
fn resolution() -> f32 {
	return purple.resolution;
}
