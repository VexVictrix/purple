//! Turning a [`Scene`](crate::scene::Scene) into GPU work. For now the
//! whole tree is flattened into one vello scene per render; groups that need
//! a layer (opacity, clip, blend) become vello layers.

mod vello;

pub(crate) use vello::encode;
