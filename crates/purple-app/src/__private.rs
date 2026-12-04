//! What purple's procedural macros expand to. Not public API: only
//! `#[purple_app::main]` and `#[purple_app::application]` should use this.

use std::fmt::Display;

use crate::gpu::GpuOptions;
use crate::{AppContext, Purple};

pub use crate::state::{InferredWindowSetup, InitializedWindow, infer_field};

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
pub use wasm_bindgen;

/// What an app's main function may return: nothing, or a `Result` whose
/// error is shown when the app stops because of it.
pub trait MainResult {
	fn into_error(self) -> Option<String>;
}

impl MainResult for () {
	fn into_error(self) -> Option<String> {
		None
	}
}

impl<E: Display> MainResult for Result<(), E> {
	fn into_error(self) -> Option<String> {
		self.err().map(|e| e.to_string())
	}
}

/// Run an app: set up logging (warnings and errors; on the web, panics
/// too), then run `init` once the GPU is ready. An error from `init`, or
/// from starting up, stops the app and is shown: on native it is printed
/// and the process exits with code 1; on the web it is logged to the
/// console.
pub fn run<R: MainResult>(options: GpuOptions, init: impl FnOnce(&AppContext) -> R + 'static) {
	// Warnings and errors by default (purple reports problems with these);
	// on native `RUST_LOG` overrides it.
	crosslog::init(crosslog::prelude::Level::Warn);
	#[cfg(all(target_family = "wasm", target_os = "unknown"))]
	std::panic::set_hook(Box::new(|info| web_sys::console::error_1(&info.to_string().into())));

	// On native `run_with` returns when the app ends, so an error from `init`
	// is kept and reported then. On the web it returns right away and `init`
	// runs later, so the error is reported where it happens.
	let failed = std::rc::Rc::new(std::cell::RefCell::new(None::<String>));
	let store = failed.clone();
	let started = Purple::run_with(options, move |app| {
		if let Some(error) = init(app).into_error() {
			if cfg!(all(target_family = "wasm", target_os = "unknown")) {
				report(&error);
			} else {
				*store.borrow_mut() = Some(error);
			}
			app.exit();
		}
	});
	let error = started
		.err()
		.map(|e| e.to_string())
		.or_else(|| failed.borrow_mut().take());
	if let Some(error) = error {
		report(&error);
	}
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn report(error: &str) {
	eprintln!("error: {error}");
	std::process::exit(1);
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn report(error: &str) {
	web_sys::console::error_1(&format!("purple: {error}").into());
}
