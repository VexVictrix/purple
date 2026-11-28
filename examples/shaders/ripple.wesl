// A ripple + vignette post-process, written in WESL: it imports purple's
// effect API (from purple's `wesl` feature) and a helper from util.wesl.
import purple::effect::{source_sample, target_size};
import package::util::vignette;

struct Params {
	time: f32,
	strength: f32,
	center: vec2f,
}
@group(1) @binding(0) var<uniform> params: Params;

fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
	let aspect = vec2f(target_size().x / target_size().y, 1.0);
	let offset = (uv - params.center) * aspect;
	let dist = length(offset);
	let wave = sin(dist * 40.0 - params.time * 6.0) * 0.015 * params.strength / (1.0 + dist * 8.0);
	let dir = select(vec2f(0.0), offset / dist, dist > 0.0001);
	let color = source_sample(uv + dir * wave / aspect);
	return vec4f(color.rgb * vignette(uv, params.strength), color.a);
}
