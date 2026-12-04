//! The window's size of record, and the settings that can change it.
//!
//! Only the event loop's thread writes the size: when winit reports
//! `Resized`, and right after it applies a window setting (a size set with
//! `request_inner_size` takes effect with no `Resized` on Wayland). A window,
//! on whatever thread it runs, reads this record and never the platform's
//! live size. winit changes that inside its own event dispatch, so a window
//! thread reading it could see it change halfway through a frame.

use std::sync::atomic::{AtomicU64, Ordering};

use winit::dpi::PhysicalSize;
use winit::window::{Fullscreen, Window};

use crate::app::Setting;
use crate::math::Dimensions;

/// A window's size in physical pixels, as the event loop's thread last saw it.
#[derive(Debug)]
pub(crate) struct WindowSize(AtomicU64);

impl WindowSize {
	pub(crate) fn new(size: PhysicalSize<u32>) -> Self {
		Self(AtomicU64::new(pack(size)))
	}

	/// Event loop's thread only. Returns whether the size changed.
	pub(crate) fn record(&self, size: PhysicalSize<u32>) -> bool {
		self.0.swap(pack(size), Ordering::AcqRel) != pack(size)
	}

	pub(crate) fn get(&self) -> Dimensions<u32> {
		let packed = self.0.load(Ordering::Acquire);
		Dimensions::new((packed >> 32) as u32, packed as u32)
	}
}

fn pack(size: PhysicalSize<u32>) -> u64 {
	(u64::from(size.width) << 32) | u64::from(size.height)
}

/// Event loop's thread: apply `setting` if it is one the platform window
/// handles (title, size, min size, fullscreen, decorations, resizable), then
/// record the window's size. Returns the setting back if it is for the
/// window itself to apply (vsync, redraw mode).
pub(crate) fn apply_platform(window: &Window, size: &WindowSize, setting: Setting) -> Option<Setting> {
	match setting {
		Setting::Title(title) => window.set_title(&title),
		Setting::Size(width, height) => {
			let _ = window.request_inner_size(PhysicalSize::new(width, height));
		}
		Setting::MinSize(min) => window.set_min_inner_size(min.map(|s| PhysicalSize::new(s.width, s.height))),
		Setting::Fullscreen(on) => window.set_fullscreen(on.then_some(Fullscreen::Borderless(None))),
		Setting::Decorations(on) => window.set_decorations(on),
		Setting::Resizable(on) => window.set_resizable(on),
		#[cfg(free_unix)]
		Setting::LayerShell(layer_shell) => {
			use winit::platform::wayland::WindowExtWayland;
			window.set_layer_shell(super::layer::to_winit(&layer_shell));
		}
		#[cfg(not(free_unix))]
		Setting::LayerShell(_) => {}
		setting @ (Setting::Vsync(_) | Setting::Redraw(_)) => return Some(setting),
	}
	size.record(window.inner_size());
	window.request_redraw();
	None
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn record_and_get_round_trip() {
		let size = WindowSize::new(PhysicalSize::new(800, 600));
		assert_eq!(size.get(), Dimensions::new(800, 600));
		assert!(size.record(PhysicalSize::new(u32::MAX, 1)));
		assert_eq!(size.get(), Dimensions::new(u32::MAX, 1));
		assert!(!size.record(PhysicalSize::new(u32::MAX, 1)));
	}
}
