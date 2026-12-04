//! `#[derive(ShaderParams)]`: layout by WGSL's uniform rules, checked on the
//! CPU here and against a real shader in `effects.rs`.
#![cfg(feature = "macros")]

use purple_gfx::prelude::*;

#[derive(ShaderParams)]
struct Inner {
	tint: Color,
}

#[derive(ShaderParams)]
struct Small {
	a: f32,
}

#[derive(ShaderParams)]
struct Params {
	mix: f32,
	offset: Vec2,
	flags: [u32; 3],
	on: bool,
	inner: Inner,
	small: Small,
	last: f32,
}

fn sample() -> Params {
	Params {
		mix: 0.25,
		offset: Vec2::new(3.0, 4.0),
		flags: [7, 8, 9],
		on: true,
		inner: Inner {
			tint: Color::new(255, 0, 51, 255),
		},
		small: Small { a: 1.5 },
		last: -2.0,
	}
}

fn f32_at(bytes: &[u8], offset: usize) -> f32 {
	f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
	u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[test]
fn fields_land_at_wgsl_uniform_offsets() {
	let bytes = sample().to_bytes();
	assert_eq!(
		bytes.len(),
		80,
		"68 bytes of fields, rounded up to the 16-byte struct alignment"
	);
	assert_eq!(f32_at(&bytes, 0), 0.25); // mix: f32 at 0
	assert_eq!((f32_at(&bytes, 8), f32_at(&bytes, 12)), (3.0, 4.0)); // offset: vec2f, 8-aligned
	assert_eq!((u32_at(&bytes, 16), u32_at(&bytes, 20), u32_at(&bytes, 24)), (7, 8, 9)); // vec3u, 16-aligned
	assert_eq!(u32_at(&bytes, 28), 1); // on: bool as u32, packed after the vec3
	assert_eq!(f32_at(&bytes, 32), 1.0); // inner.tint.r (vec4f), struct at 32
	assert_eq!(f32_at(&bytes, 40), 0.2); // inner.tint.b
	assert_eq!(f32_at(&bytes, 48), 1.5); // small.a: the struct is 16-aligned...
	assert_eq!(f32_at(&bytes, 64), -2.0); // ...and takes 16 bytes before `last`
}

#[test]
fn layout_constants() {
	use purple_gfx::shader::ShaderField;
	assert_eq!((Small::NATURAL_ALIGN, Small::NATURAL_SIZE), (4, 4));
	assert_eq!((Small::ALIGN, Small::SIZE), (16, 16));
	assert_eq!((Inner::ALIGN, Inner::SIZE), (16, 16));
	assert_eq!((Params::NATURAL_ALIGN, Params::NATURAL_SIZE), (16, 80));
}

#[test]
fn wgsl_declarations_match_the_layout() {
	assert_eq!(
		Params::wgsl(),
		"struct Inner {\n\ttint: vec4f,\n}\n\
		 struct Small {\n\ta: f32,\n}\n\
		 struct Params {\n\
		 \tmix: f32,\n\
		 \toffset: vec2f,\n\
		 \tflags: vec3u,\n\
		 \ton: u32,\n\
		 \tinner: Inner,\n\
		 \t@align(16) @size(16) small: Small,\n\
		 \tlast: f32,\n\
		 }\n"
	);
}

#[test]
fn a_struct_used_twice_is_declared_once() {
	#[derive(ShaderParams)]
	struct Twice {
		a: Small,
		b: Small,
	}
	assert_eq!(Twice::wgsl().matches("struct Small").count(), 1);
}
