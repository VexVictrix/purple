//! A panel: a layer surface along the top of the screen (see
//! `purple_app::window::layer`).
//!
//! It reserves its height, so maximized windows stay below it. Click it to
//! move it to the other edge; Esc (after a click, which gives it the
//! keyboard) closes it.
//!
//! Needs a Wayland compositor with the layer shell: Sway, Hyprland, KDE,
//! or Waycore nested in your desktop. Not GNOME.
//!
//!     cargo run --example panel

use std::time::Instant;

use purple_app::prelude::*;

const HEIGHT: u32 = 36;
const PADDING: f64 = 14.0;

struct Panel {
	top: bool,
	started: Instant,
	shown_secs: u64,
	style: TextStyle,
	label: NodeId<Text>,
	clock: NodeId<Text>,
}

#[purple_app::main]
fn main(app: &AppContext) -> purple_app::Result<()> {
	let config = WindowConfig::new()
		// Width 0: stretched between the left and right anchors.
		.with_size(0, HEIGHT)
		// A few frames a second is plenty for a clock; frames where nothing
		// changed draw nothing.
		.with_redraw(Redraw::TargetFps(4.0))
		.with_layer_shell(layer_shell(true));
	app.create_window(config, panel)?;
	Ok(())
}

/// A bar along the top or bottom edge.
fn layer_shell(top: bool) -> LayerShell {
	let edge = if top { Anchor::TOP } else { Anchor::BOTTOM };
	LayerShell::new("purple-panel")
		.with_anchor(edge | Anchor::LEFT | Anchor::RIGHT)
		.with_exclusive_zone(ExclusiveZone::Auto)
		.with_keyboard(KeyboardMode::OnDemand)
}

fn panel(w: &mut WindowSetup<Panel>) -> Panel {
	w.canvas.set_background(Color::rgb(30, 22, 46));
	let fonts = w.gpu().fonts().clone();
	let style = TextStyle::new(16.0, Color::rgb(230, 220, 250));
	let root = w.scene.root();
	let label = w
		.scene
		.add(root, Text::new(&fonts, "purple panel: click to move me", &style));
	let clock = w.scene.add(root, Text::new(&fonts, "", &style));

	w.on.frame += |s, ctx| {
		let secs = s.started.elapsed().as_secs();
		if secs != s.shown_secs || ctx.scene[s.clock].layout.width() == 0.0 {
			s.shown_secs = secs;
			let size = ctx.size();
			let text = format!("{}x{}  up {secs} s", size.width, size.height);
			ctx.scene[s.clock].layout = TextLayout::new(ctx.gpu().fonts(), &text, &s.style);
			place(s, ctx);
		}
	};
	w.on.resized += |s, ctx| place(s, ctx);
	w.on.mouse_down += |s, ctx, _button| {
		s.top = !s.top;
		ctx.window().set_layer_shell(layer_shell(s.top));
	};
	w.on.key_down += |_, ctx, key| {
		if key.key == Key::Escape {
			ctx.close();
		}
	};

	Panel {
		top: true,
		started: Instant::now(),
		shown_secs: u64::MAX,
		style,
		label,
		clock,
	}
}

/// The label on the left, the clock on the right, both centred vertically.
fn place(s: &Panel, ctx: &mut WindowContext<Panel>) {
	let size = ctx.size();
	let middle = |layout: &TextLayout| (size.height as f64 - layout.height() as f64) / 2.0;
	let label = &mut ctx.scene[s.label];
	label.transform = Affine::IDENTITY.translate(PADDING, middle(&label.layout));
	let clock = &mut ctx.scene[s.clock];
	let x = size.width as f64 - PADDING - clock.layout.width() as f64;
	clock.transform = Affine::IDENTITY.translate(x, middle(&clock.layout));
}
