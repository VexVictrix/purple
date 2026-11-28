// Helpers shared by the example effects (imported with WESL).

fn vignette(uv: vec2f, strength: f32) -> f32 {
	let d = distance(uv, vec2f(0.5));
	return 1.0 - smoothstep(0.35, 0.85, d) * strength;
}
