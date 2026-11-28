fn main() {
	// `threaded`: windows run on their own threads. Native only; the web is
	// single-threaded.
	println!("cargo::rustc-check-cfg=cfg(threaded)");
	let wasm = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");
	if std::env::var_os("CARGO_FEATURE_THREADS").is_some()
		&& std::env::var_os("CARGO_FEATURE_WINDOW").is_some()
		&& !wasm
	{
		println!("cargo::rustc-cfg=threaded");
	}

	// Shaders are compiled from WESL to WGSL at build time, so nothing is
	// compiled at runtime (keeps the web build small).
	if std::env::var_os("CARGO_FEATURE_WINDOW").is_some() {
		wesl::Wesl::new("shaders").build_artifact(&"package::present".parse().unwrap(), "present");
	}
}
