fn main() {
	// purple's WESL package (`import purple::effect::...`): the effect API
	// with its helper functions marked `public`, which WESL requires for
	// importing them from another package. Plain WGSL effects use the
	// unmarked file as-is.
	if std::env::var_os("CARGO_FEATURE_WESL").is_some() {
		const API: &str = "src/shader/wgsl/effect_api.wgsl";
		println!("cargo::rerun-if-changed={API}");
		let api = std::fs::read_to_string(API).unwrap_or_else(|e| panic!("read {API}: {e}"));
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
}
