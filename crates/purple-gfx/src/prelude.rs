//! Everything a typical program needs: `use purple_gfx::prelude::*;`.

pub use crate::canvas::*;
pub use crate::color::*;
pub use crate::gpu::{Gpu, GpuOptions, RenderCore, Texture};
pub use crate::math::*;
pub use crate::scene::*;
pub use crate::shader::{CustomPass, Effect, Filter as EffectFilter, Reach, ShaderParams};
pub use crate::text::*;
pub use crate::{Error, Result};
#[cfg(feature = "macros")]
pub use purple_macros::ShaderParams;
