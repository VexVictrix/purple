use std::sync::{Arc, Mutex, MutexGuard};

use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache, SourceCacheOptions};

use crate::prim::Color;
use crate::{Error, Result};

#[cfg(feature = "default-font")]
const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

/// The font collection, shared by every canvas (reach it with [`Gpu::fonts`](crate::gpu::Gpu::fonts)).
///
/// Holds the system fonts (on native), the bundled Inter font (with the
/// `default-font` feature), and anything you [`load`](Fonts::load).
/// Cheap to clone.
#[derive(Clone)]
pub struct Fonts {
	inner: Arc<Mutex<FontsInner>>,
}

pub(crate) struct FontsInner {
	pub(crate) font_cx: parley::FontContext,
	pub(crate) layout_cx: parley::LayoutContext<Color>,
	default_family: String,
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
			inner: Arc::new(Mutex::new(FontsInner {
				font_cx,
				layout_cx: parley::LayoutContext::new(),
				default_family,
			})),
		}
	}

	/// Add a TrueType/OpenType font (or collection). Returns the family
	/// names it contains; use them in [`TextStyle::with_font`](super::TextStyle::with_font).
	pub fn load(&self, data: impl Into<Vec<u8>>) -> Result<Vec<String>> {
		let families = register(&mut self.lock().font_cx, data.into());
		if families.is_empty() {
			return Err(Error::Font("no fonts found in the data".into()));
		}
		Ok(families)
	}

	/// The family used when a [`TextStyle`](super::TextStyle) doesn't name
	/// one: "Inter" with the `default-font` feature, otherwise "sans-serif".
	pub fn default_family(&self) -> String {
		self.lock().default_family.clone()
	}

	/// Make `family` the default for styles that don't name a font.
	pub fn set_default_family(&self, family: impl Into<String>) {
		self.lock().default_family = family.into();
	}

	pub(crate) fn lock(&self) -> MutexGuard<'_, FontsInner> {
		self.inner.lock().unwrap_or_else(|e| e.into_inner())
	}
}

impl FontsInner {
	pub(crate) fn default_family(&self) -> &str {
		&self.default_family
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
