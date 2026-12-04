import purple::effect::source_sample;

fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
	let c = source_sample(uv);
	return vec4f(c.a - c.rgb, c.a);
}
