//! Text: [`Fonts`] (shared, on the [`Gpu`](crate::gpu::Gpu)), [`TextStyle`],
//! and [`TextLayout`] (shape once, draw many times). Layout is parley;
//! glyphs are drawn by vello_gpu.

pub mod fonts;
pub mod layout;
pub mod style;

pub use fonts::Fonts;
pub use layout::TextLayout;
pub use style::{Alignment, TextStyle};
