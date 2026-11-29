fn main() {
	// `threaded`: windows run on their own threads. Native only; the web is
	// single-threaded.
	println!("cargo::rustc-check-cfg=cfg(threaded)");
	// Same test as `cfg(all(target_family = "wasm", target_os = "unknown"))`.
	let family = std::env::var("CARGO_CFG_TARGET_FAMILY").unwrap_or_default();
	let wasm =
		family.split(',').any(|f| f == "wasm") && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("unknown");
	if std::env::var_os("CARGO_FEATURE_THREADS").is_some()
		&& std::env::var_os("CARGO_FEATURE_WINDOW").is_some()
		&& !wasm
	{
		println!("cargo::rustc-cfg=threaded");
	}

	// purple's WESL package (`import purple::effect::...`): the effect API
	// with its helper functions marked `public`, which WESL requires for
	// importing them from another package. Plain WGSL effects use the
	// unmarked file as-is.
	if std::env::var_os("CARGO_FEATURE_WESL").is_some() {
		println!("cargo::rerun-if-changed=shaders/effect_api.wgsl");
		let api = std::fs::read_to_string("shaders/effect_api.wgsl").expect("read shaders/effect_api.wgsl");
		let public: String = api
			.lines()
			.map(|line| match line.strip_prefix("fn ") {
				Some(rest) => format!("public fn {rest}\n"),
				None => format!("{line}\n"),
			})
			.collect();
		let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("effect_api.wesl");
		std::fs::write(out, public).expect("write effect_api.wesl");
	}

	// Shaders are compiled from WESL to WGSL at build time, so nothing is
	// compiled at runtime (keeps the web build small).
	if std::env::var_os("CARGO_FEATURE_WINDOW").is_some() {
		let present = wesl::Compiler::default()
			.compile("shaders/present.wesl")
			.unwrap_or_else(|e| panic!("WESL error in shaders/present.wesl:\n{e}"));
		present.emit_rerun_if_changed();
		present.write_artifact("present");
	}
}
