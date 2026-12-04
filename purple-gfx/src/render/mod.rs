//! Turning a [`Scene`](crate::scene::Scene) into GPU work. Groups with
//! effects are rendered first, each into a texture of its own
//! ([`layers`]); then the whole tree is flattened into one vello scene,
//! with those textures in place of the groups. Groups that need a layer
//! (opacity, clip, blend) become vello layers.

mod layers;
mod vello;

pub(crate) use layers::{Area as LayerArea, LayerState, render_layers};
pub(crate) use vello::encode;
