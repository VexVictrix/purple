fn main() {
	// Shaders are compiled from WESL to WGSL at build time, so nothing is
	// compiled at runtime (keeps the web build small).
	if std::env::var_os("CARGO_FEATURE_WINDOW").is_some() {
		wesl::Wesl::new("shaders").build_artifact(&"package::present".parse().unwrap(), "present");
	}
}
