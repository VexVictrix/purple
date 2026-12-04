//! The storage behind a [`Scene`](super::Scene): one `Vec` of slots with
//! generations. Freed slots are reused, so a scene whose nodes come and go
//! stays the same size.

use super::node::Node;

pub(crate) struct Entry {
	pub(crate) node: Node,
	pub(crate) parent: Option<u32>,
	/// In drawing order. Only groups have children.
	pub(crate) children: Vec<u32>,
	/// The scene version of this node's last change.
	pub(crate) changed: u64,
	/// The latest `changed` in this node's subtree (itself included), and of
	/// removals from it.
	pub(crate) subtree: u64,
}

struct Slot {
	generation: u32,
	entry: Option<Entry>,
}

#[derive(Default)]
pub(crate) struct Arena {
	slots: Vec<Slot>,
	free: Vec<u32>,
	live: usize,
}

impl Arena {
	/// Store `entry`; returns its index and generation.
	pub(crate) fn insert(&mut self, entry: Entry) -> (u32, u32) {
		self.live += 1;
		match self.free.pop() {
			Some(index) => {
				let slot = &mut self.slots[index as usize];
				debug_assert!(slot.entry.is_none());
				slot.entry = Some(entry);
				(index, slot.generation)
			}
			None => {
				let index = u32::try_from(self.slots.len()).expect("more than 2^32 scene nodes");
				self.slots.push(Slot {
					generation: 0,
					entry: Some(entry),
				});
				(index, 0)
			}
		}
	}

	/// The entry at `index`, if it is live and of `generation`.
	pub(crate) fn get(&self, index: u32, generation: u32) -> Option<&Entry> {
		let slot = self.slots.get(index as usize)?;
		if slot.generation != generation {
			return None;
		}
		slot.entry.as_ref()
	}

	/// The live entry at `index`. Indexes stored in the tree (parents and
	/// children) are always live.
	pub(crate) fn entry(&self, index: u32) -> &Entry {
		self.slots[index as usize]
			.entry
			.as_ref()
			.expect("scene tree points at a free slot")
	}

	pub(crate) fn entry_mut(&mut self, index: u32) -> &mut Entry {
		self.slots[index as usize]
			.entry
			.as_mut()
			.expect("scene tree points at a free slot")
	}

	pub(crate) fn generation(&self, index: u32) -> u32 {
		self.slots[index as usize].generation
	}

	/// Free the slot at `index`: handles to it stop working, and the slot is
	/// reused by a later insert.
	pub(crate) fn remove(&mut self, index: u32) -> Entry {
		let slot = &mut self.slots[index as usize];
		let entry = slot.entry.take().expect("removing a free slot");
		slot.generation = slot.generation.wrapping_add(1);
		self.free.push(index);
		self.live -= 1;
		entry
	}

	/// Live entries.
	pub(crate) fn len(&self) -> usize {
		self.live
	}

	/// Slots, live and free.
	pub(crate) fn capacity(&self) -> usize {
		self.slots.len()
	}
}
