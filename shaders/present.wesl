// Copies a window's backbuffer canvas onto its surface, 1:1.
// The canvas holds sRGB-encoded, premultiplied RGBA8; the surface view is
// always a non-sRGB format, so values pass through unchanged.

@group(0) @binding(0) var source: texture_2d<f32>;

// One triangle that covers the whole screen.
@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
	let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
	return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
	let size = vec2i(textureDimensions(source));
	let texel = clamp(vec2i(position.xy), vec2i(0), size - vec2i(1));
	return textureLoad(source, texel, 0);
}

// For sRGB surfaces that can't be given a non-sRGB view (WebGL2): decode
// to linear here so the hardware's sRGB encode restores the canvas values.
fn srgb_to_linear(c: vec3f) -> vec3f {
	return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

@fragment
fn fs_main_srgb(@builtin(position) position: vec4f) -> @location(0) vec4f {
	let size = vec2i(textureDimensions(source));
	let texel = clamp(vec2i(position.xy), vec2i(0), size - vec2i(1));
	let c = textureLoad(source, texel, 0);
	return vec4f(srgb_to_linear(c.rgb), c.a);
}
