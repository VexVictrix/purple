fn main() {
	// `threaded`: windows run on their own threads. Native only; the web is
	// single-threaded.
	println!("cargo::rustc-check-cfg=cfg(threaded)");
	// Same test as `cfg(all(target_family = "wasm", target_os = "unknown"))`.
	let family = std::env::var("CARGO_CFG_TARGET_FAMILY").unwrap_or_default();
	let wasm =
		family.split(',').any(|f| f == "wasm") && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("unknown");
	if std::env::var_os("CARGO_FEATURE_THREADS").is_some() && !wasm {
		println!("cargo::rustc-cfg=threaded");
	}
	// `free_unix`: Linux and the BSDs, where winit has Wayland (and X11).
	println!("cargo::rustc-check-cfg=cfg(free_unix)");
	let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
	let unix = family.split(',').any(|f| f == "unix");
	if unix && !matches!(os.as_str(), "macos" | "ios" | "tvos" | "visionos" | "watchos" | "android" | "redox" | "emscripten") {
		println!("cargo::rustc-cfg=free_unix");
	}

	// Shaders are compiled from WESL to WGSL at build time, so nothing is
	// compiled at runtime (keeps the web build small).
	const PRESENT: &str = "src/window/present.wesl";
	let present = wesl::Compiler::default()
		.compile(PRESENT)
		.unwrap_or_else(|e| panic!("WESL error in {PRESENT}:\n{e}"));
	present.emit_rerun_if_changed();
	present.write_artifact("present");
}
