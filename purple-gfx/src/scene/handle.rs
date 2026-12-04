//! Typed node handles.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use super::node::Node;

/// A handle to a node in a [`Scene`](super::Scene): an index and a
/// generation, so a handle to a removed node never reaches the node that
/// later reuses its slot. `Copy`, and valid for as long as the node lives.
///
/// `K` is the node's kind ([`Group`](super::Group), [`Path`](super::Path),
/// [`Text`](super::Text), [`Image`](super::Image)), so `scene[id]` gives you
/// that type. `NodeId<Node>` (or plain `NodeId`) is a handle to a node of
/// any kind; every handle turns into one with [`erase`](Self::erase).
pub struct NodeId<K = Node> {
	pub(crate) index: u32,
	pub(crate) generation: u32,
	kind: PhantomData<fn() -> K>,
}

impl<K> NodeId<K> {
	pub(crate) const fn new(index: u32, generation: u32) -> Self {
		Self {
			index,
			generation,
			kind: PhantomData,
		}
	}

	/// The same node, as a handle to a node of any kind.
	pub const fn erase(self) -> NodeId<Node> {
		NodeId::new(self.index, self.generation)
	}

	/// The same slot and generation with another kind. Indexing with it
	/// panics if the node isn't of kind `T`.
	#[cfg(test)]
	pub(crate) const fn cast<T>(self) -> NodeId<T> {
		NodeId::new(self.index, self.generation)
	}
}

// Derives would require `K: Clone` etc.
impl<K> Clone for NodeId<K> {
	fn clone(&self) -> Self {
		*self
	}
}

impl<K> Copy for NodeId<K> {}

impl<K> PartialEq for NodeId<K> {
	fn eq(&self, other: &Self) -> bool {
		(self.index, self.generation) == (other.index, other.generation)
	}
}

impl<K> Eq for NodeId<K> {}

impl<K> Hash for NodeId<K> {
	fn hash<H: Hasher>(&self, state: &mut H) {
		(self.index, self.generation).hash(state);
	}
}

impl<K> fmt::Debug for NodeId<K> {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		let kind = std::any::type_name::<K>().rsplit("::").next().unwrap_or("?");
		write!(f, "NodeId<{kind}>({}v{})", self.index, self.generation)
	}
}
