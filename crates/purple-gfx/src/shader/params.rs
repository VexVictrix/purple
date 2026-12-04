//! Shader parameters laid out by WGSL's uniform rules, so a Rust struct and
//! the matching WGSL struct agree byte for byte.
//!
//! Usually derived: `#[derive(ShaderParams)]` on a struct whose fields are
//! [`ShaderField`]s. Then `params.to_bytes()` gives the bytes to pass to an
//! effect, and `MyParams::wgsl()` the WGSL declaration to put in the shader.
//!
//! ```ignore
//! #[derive(ShaderParams)]
//! struct Ripple { time: f32, strength: f32, center: Vec2 }
//!
//! let effect = Effect::new(gpu, &format!("{}{SOURCE}", Ripple::wgsl()))?;
//! canvas.apply_effect(&effect, &Ripple { time, strength: 1.0, center })?;
//! ```

use std::borrow::Cow;

use crate::color::Color;
use crate::math::{Point, Vec2};

/// A value that can be a field of a [`ShaderParams`] struct: its WGSL type,
/// and its alignment, size and bytes in a uniform buffer.
///
/// Implemented for `f32`, `i32`, `u32`, `bool` (a `u32` in WGSL: uniforms
/// can't hold `bool`), `[f32; 2..=4]` / `[i32; 2..=4]` / `[u32; 2..=4]`
/// (`vec2f`…`vec4u`), [`Vec2`] and [`Point`] (`vec2f`), [`Color`] (`vec4f`,
/// components 0–1 as stored: sRGB-encoded, straight alpha), and derived
/// [`ShaderParams`] structs (nested structs).
pub trait ShaderField {
	/// Alignment as a member of a uniform struct.
	const ALIGN: usize;
	/// Bytes taken as a member of a uniform struct (before the next member).
	const SIZE: usize;
	/// Alignment WGSL gives the type by itself. Differs from `ALIGN` for
	/// nested structs, whose members then get `@align`.
	const NATURAL_ALIGN: usize = Self::ALIGN;
	/// Size WGSL gives the type by itself. Differs from `SIZE` for nested
	/// structs, whose members then get `@size`.
	const NATURAL_SIZE: usize = Self::SIZE;

	/// The WGSL type, e.g. `vec2f` or a struct's name.
	fn wgsl_type() -> String;

	/// Write the value into `out`, which is exactly `SIZE` bytes long.
	fn write(&self, out: &mut [u8]);

	/// Add the WGSL declarations this type needs (struct types, nested ones
	/// first) to `out`, skipping ones already there.
	fn declarations(_out: &mut Vec<String>) {}
}

/// A struct usable as an effect's parameters (`@group(1) @binding(0) var<uniform>`).
/// Derive it: `#[derive(ShaderParams)]`.
pub trait ShaderParams: ShaderField {
	/// The WGSL declarations of this struct and the structs it contains.
	fn wgsl() -> String {
		let mut declarations = Vec::new();
		Self::declarations(&mut declarations);
		declarations.concat()
	}

	/// The bytes of a uniform buffer holding this value (a multiple of 16).
	fn to_bytes(&self) -> Vec<u8> {
		let mut bytes = vec![0; round_up(16, Self::SIZE)];
		self.write(&mut bytes[..Self::SIZE]);
		bytes
	}
}

/// What effects accept as parameters: raw bytes (`&[u8]`, `&[u8; N]`,
/// `&Vec<u8>`), `&()` for none, or a [`ShaderParams`] struct.
pub trait EffectParams {
	fn effect_bytes(&self) -> Cow<'_, [u8]>;
}

impl EffectParams for [u8] {
	fn effect_bytes(&self) -> Cow<'_, [u8]> {
		Cow::Borrowed(self)
	}
}

impl<const N: usize> EffectParams for [u8; N] {
	fn effect_bytes(&self) -> Cow<'_, [u8]> {
		Cow::Borrowed(self)
	}
}

impl EffectParams for Vec<u8> {
	fn effect_bytes(&self) -> Cow<'_, [u8]> {
		Cow::Borrowed(self)
	}
}

impl EffectParams for () {
	fn effect_bytes(&self) -> Cow<'_, [u8]> {
		Cow::Borrowed(&[])
	}
}

impl<T: ShaderParams> EffectParams for T {
	fn effect_bytes(&self) -> Cow<'_, [u8]> {
		Cow::Owned(self.to_bytes())
	}
}

/// `n` rounded up to a multiple of `align`.
pub const fn round_up(align: usize, n: usize) -> usize {
	n.div_ceil(align) * align
}

#[doc(hidden)]
pub const fn max(a: usize, b: usize) -> usize {
	if a > b { a } else { b }
}

/// One WGSL struct member, with `@align` / `@size` where the uniform layout
/// differs from the type's own (nested structs). Used by the derive.
#[doc(hidden)]
pub fn member<T: ShaderField>(name: &str) -> String {
	let mut line = String::from("\t");
	if T::ALIGN != T::NATURAL_ALIGN {
		line += &format!("@align({}) ", T::ALIGN);
	}
	if T::SIZE != T::NATURAL_SIZE {
		line += &format!("@size({}) ", T::SIZE);
	}
	line += &format!("{name}: {},\n", T::wgsl_type());
	line
}

macro_rules! scalar {
	($ty:ty, $wgsl:literal) => {
		impl ShaderField for $ty {
			const ALIGN: usize = 4;
			const SIZE: usize = 4;

			fn wgsl_type() -> String {
				$wgsl.into()
			}

			fn write(&self, out: &mut [u8]) {
				out.copy_from_slice(&self.to_le_bytes());
			}
		}
	};
}

scalar!(f32, "f32");
scalar!(i32, "i32");
scalar!(u32, "u32");

impl ShaderField for bool {
	const ALIGN: usize = 4;
	const SIZE: usize = 4;

	fn wgsl_type() -> String {
		"u32".into()
	}

	fn write(&self, out: &mut [u8]) {
		out.copy_from_slice(&u32::from(*self).to_le_bytes());
	}
}

macro_rules! vector {
	($elem:ty, $n:literal, $align:literal, $wgsl:literal) => {
		impl ShaderField for [$elem; $n] {
			const ALIGN: usize = $align;
			const SIZE: usize = 4 * $n;

			fn wgsl_type() -> String {
				$wgsl.into()
			}

			fn write(&self, out: &mut [u8]) {
				for (chunk, value) in out.chunks_exact_mut(4).zip(self) {
					chunk.copy_from_slice(&value.to_le_bytes());
				}
			}
		}
	};
}

vector!(f32, 2, 8, "vec2f");
vector!(f32, 3, 16, "vec3f");
vector!(f32, 4, 16, "vec4f");
vector!(i32, 2, 8, "vec2i");
vector!(i32, 3, 16, "vec3i");
vector!(i32, 4, 16, "vec4i");
vector!(u32, 2, 8, "vec2u");
vector!(u32, 3, 16, "vec3u");
vector!(u32, 4, 16, "vec4u");

impl ShaderField for Vec2 {
	const ALIGN: usize = 8;
	const SIZE: usize = 8;

	fn wgsl_type() -> String {
		"vec2f".into()
	}

	fn write(&self, out: &mut [u8]) {
		[self.x as f32, self.y as f32].write(out);
	}
}

impl ShaderField for Point {
	const ALIGN: usize = 8;
	const SIZE: usize = 8;

	fn wgsl_type() -> String {
		"vec2f".into()
	}

	fn write(&self, out: &mut [u8]) {
		[self.x as f32, self.y as f32].write(out);
	}
}

impl ShaderField for Color {
	const ALIGN: usize = 16;
	const SIZE: usize = 16;

	fn wgsl_type() -> String {
		"vec4f".into()
	}

	fn write(&self, out: &mut [u8]) {
		[self.r, self.g, self.b, self.a].map(|c| c as f32 / 255.0).write(out);
	}
}
