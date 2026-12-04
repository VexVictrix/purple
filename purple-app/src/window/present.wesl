// Copies a window's backbuffer canvas onto its surface, 1:1, at the top-left.
// Never scaled: if the surface is bigger than the canvas (the window grew
// after the frame began; the next frame catches up), the rest is black.
// The canvas holds sRGB-encoded, premultiplied RGBA8; the surface view is
// always a non-sRGB format, so values pass through unchanged.
//
// The canvas texture may be allocated larger than the canvas (so resizing
// rarely reallocates it); `canvas_size` is the part in use, at its top-left.

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> canvas_size: vec4u;

// The canvas pixel shown at `position`, or opaque black outside the canvas.
fn canvas_texel(position: vec4f) -> vec4f {
	let texel = vec2i(position.xy);
	if any(texel >= vec2i(canvas_size.xy)) {
		return vec4f(0.0, 0.0, 0.0, 1.0);
	}
	return textureLoad(source, texel, 0);
}

// One triangle that covers the whole screen.
@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
	let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
	return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
	return canvas_texel(position);
}

// For sRGB surfaces that can't be given a non-sRGB view (WebGL2): decode
// to linear here so the hardware's sRGB encode restores the canvas values.
fn srgb_to_linear(c: vec3f) -> vec3f {
	return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

@fragment
fn fs_main_srgb(@builtin(position) position: vec4f) -> @location(0) vec4f {
	let c = canvas_texel(position);
	return vec4f(srgb_to_linear(c.rgb), c.a);
}
