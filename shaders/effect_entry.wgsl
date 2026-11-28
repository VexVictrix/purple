// purple effect entry points, appended after every effect. They only call
// the user's `effect(uv, pixel)` and use no API names, so they work whether
// the API was appended or imported (and renamed) through WESL.

struct PurpleVertex {
	@builtin(position) position: vec4f,
	@location(0) uv: vec2f,
}

// One triangle covering the target; uv is 0..1 with (0, 0) top-left.
@vertex
fn purple_vs(@builtin(vertex_index) index: u32) -> PurpleVertex {
	let p = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
	var out: PurpleVertex;
	out.position = vec4f(p * 2.0 - 1.0, 0.0, 1.0);
	out.uv = vec2f(p.x, 1.0 - p.y);
	return out;
}

@fragment
fn purple_fs(in: PurpleVertex) -> @location(0) vec4f {
	return effect(in.uv, in.position.xy);
}
