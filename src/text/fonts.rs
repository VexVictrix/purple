use std::cell::RefCell;
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak};

use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache, SourceCacheOptions};

use crate::prim::Color;
use crate::{Error, Result};

#[cfg(feature = "default-font")]
const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

/// The font collection, shared by every canvas (reach it with [`Gpu::fonts`](crate::gpu::Gpu::fonts)).
///
/// Holds the system fonts (on native), the bundled Inter font (with the
/// `default-font` feature), and anything you [`load`](Fonts::load).
/// Cheap to clone, and usable from many threads at once: each thread
/// shapes text with its own contexts, which share the loaded fonts.
#[derive(Clone)]
pub struct Fonts {
	inner: Arc<FontsShared>,
}

struct FontsShared {
	/// Each thread's font context starts as a clone of this one. Its
	/// collection and source cache are `shared`, so fonts loaded into any
	/// clone (or this one) show up in all of them.
	template: Mutex<parley::FontContext>,
	default_family: RwLock<String>,
}

/// One thread's shaping state for one [`Fonts`].
struct ThreadContext {
	fonts: Weak<FontsShared>,
	font_cx: parley::FontContext,
	layout_cx: parley::LayoutContext<Color>,
}

thread_local! {
	static CONTEXTS: RefCell<Vec<ThreadContext>> = const { RefCell::new(Vec::new()) };
}

impl Fonts {
	pub(crate) fn new() -> Self {
		#[cfg_attr(not(feature = "default-font"), allow(unused_mut))]
		let mut font_cx = parley::FontContext {
			collection: Collection::new(CollectionOptions {
				shared: true,
				system_fonts: true,
			}),
			source_cache: SourceCache::new(SourceCacheOptions { shared: true }),
		};
		#[cfg(feature = "default-font")]
		let default_family = register(&mut font_cx, INTER.to_vec())
			.into_iter()
			.next()
			.unwrap_or_else(|| "sans-serif".into());
		#[cfg(not(feature = "default-font"))]
		let default_family = String::from("sans-serif");
		Self {
			inner: Arc::new(FontsShared {
				template: Mutex::new(font_cx),
				default_family: RwLock::new(default_family),
			}),
		}
	}

	/// Add a TrueType/OpenType font (or collection). Returns the family
	/// names it contains; use them in [`TextStyle::with_font`](super::TextStyle::with_font).
	pub fn load(&self, data: impl Into<Vec<u8>>) -> Result<Vec<String>> {
		let families = register(&mut self.template(), data.into());
		if families.is_empty() {
			return Err(Error::Font("no fonts found in the data".into()));
		}
		Ok(families)
	}

	/// The family used when a [`TextStyle`](super::TextStyle) doesn't name
	/// one: "Inter" with the `default-font` feature, otherwise "sans-serif".
	pub fn default_family(&self) -> String {
		self.inner
			.default_family
			.read()
			.unwrap_or_else(|e| e.into_inner())
			.clone()
	}

	/// Make `family` the default for styles that don't name a font.
	pub fn set_default_family(&self, family: impl Into<String>) {
		*self.inner.default_family.write().unwrap_or_else(|e| e.into_inner()) = family.into();
	}

	fn template(&self) -> MutexGuard<'_, parley::FontContext> {
		self.inner.template.lock().unwrap_or_else(|e| e.into_inner())
	}

	/// Run `f` with this thread's font and layout contexts, creating them
	/// on first use. No lock is held while `f` runs, so threads shape text
	/// in parallel. `f` must not shape text with these `Fonts` itself.
	pub(crate) fn with_context<R>(
		&self,
		f: impl FnOnce(&mut parley::FontContext, &mut parley::LayoutContext<Color>) -> R,
	) -> R {
		CONTEXTS.with(|contexts| {
			let mut contexts = contexts.borrow_mut();
			let index = match contexts
				.iter()
				.position(|c| std::ptr::eq(c.fonts.as_ptr(), Arc::as_ptr(&self.inner)))
			{
				Some(index) => index,
				None => {
					// Forget contexts of `Fonts` that no longer exist.
					contexts.retain(|c| c.fonts.strong_count() > 0);
					contexts.push(ThreadContext {
						fonts: Arc::downgrade(&self.inner),
						font_cx: self.template().clone(),
						layout_cx: parley::LayoutContext::new(),
					});
					contexts.len() - 1
				}
			};
			let context = &mut contexts[index];
			f(&mut context.font_cx, &mut context.layout_cx)
		})
	}
}

fn register(font_cx: &mut parley::FontContext, data: Vec<u8>) -> Vec<String> {
	let ids = font_cx.collection.register_fonts(Blob::new(Arc::new(data)), None);
	let mut names = Vec::new();
	for (family, _) in ids {
		if let Some(name) = font_cx.collection.family_name(family)
			&& !names.iter().any(|n| n == name)
		{
			names.push(name.to_string());
		}
	}
	names
}
