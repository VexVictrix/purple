//! A small UI drawn the retained way: nodes that stay in the scene and
//! change one at a time.
//!
//! - The window is [`Redraw::OnDemand`]: it draws only after input, and a
//!   frame where nothing changed draws nothing.
//! - Each button is a background and a label node. Hovering or clicking
//!   changes one or two of them, and the window redraws just those parts
//!   (the scene's damage), keeping every other pixel.
//! - The status line shows how much of the window the last redraw covered.
//!
//! Click the buttons; Esc quits.

use purple_app::prelude::*;

const IDLE: Color = Color::rgb(58, 40, 96);
const HOVER: Color = Color::rgb(92, 62, 152);
const PRESSED: Color = Color::rgb(150, 100, 230);

/// The window's state: its widgets, as handles to their nodes.
struct Ui {
	buttons: Vec<Button>,
	hovered: Option<usize>,
	pressed: Option<usize>,
	status: NodeId<Text>,
	status_style: TextStyle,
	label_style: TextStyle,
	renders: u64,
}

struct Button {
	name: &'static str,
	count: u32,
	rect: Rect,
	background: NodeId<Path>,
	label: NodeId<Text>,
}

#[purple_app::main]
fn main(app: &AppContext) -> purple_app::Result<()> {
	let config = WindowConfig::new()
		.with_title("purple: ui (retained, on demand)")
		.with_size(560, 420)
		.with_redraw(Redraw::OnDemand);
	app.create_window(config, ui)?;
	Ok(())
}

fn ui(w: &mut WindowSetup<Ui>) -> Ui {
	w.canvas.set_background(Color::rgb(22, 16, 34));
	let root = w.scene.root();
	let fonts = w.gpu().fonts().clone();
	let label_style = TextStyle::new(22.0, Color::WHITE);
	let status_style = TextStyle::new(15.0, Color::rgb(200, 185, 230));

	w.scene.add(
		root,
		Text::new(&fonts, "Fruit counter", &TextStyle::new(30.0, Color::WHITE).bold())
			.with_transform(Affine::IDENTITY.translate(40, 28)),
	);
	let buttons = ["Apples", "Pears", "Plums"]
		.into_iter()
		.enumerate()
		.map(|(i, name)| {
			let rect = rect(40.0, 96.0 + i as f64 * 84.0, 300.0, 64.0);
			// A group per button: a background and a label.
			let group = w.scene.group(root);
			let background = w.scene.add(group, Path::fill(&RoundedRect::from_rect(rect, 14.0), IDLE));
			let label = w.scene.add(group, Text::new(&fonts, "", &label_style));
			let mut button = Button {
				name,
				count: 0,
				rect,
				background,
				label,
			};
			button.relabel(w.scene, &fonts, &label_style);
			button
		})
		.collect();
	let status = w.scene.add(
		root,
		Text::new(&fonts, "move the mouse over a button", &status_style)
			.with_transform(Affine::IDENTITY.translate(40, 370)),
	);

	w.on.mouse_moved += |s, ctx, at| {
		let hovered = s.buttons.iter().position(|b| b.rect.contains((at.x, at.y)));
		s.hover(ctx.scene, hovered);
	};
	w.on.mouse_left += |s, ctx| s.hover(ctx.scene, None);
	w.on.mouse_down += |s, ctx, button| {
		if button == MouseButton::Left
			&& let Some(i) = s.hovered
		{
			s.pressed = Some(i);
			let b = &mut s.buttons[i];
			b.count += 1;
			ctx.scene[b.background].paint = PRESSED.into();
			let fonts = ctx.gpu().fonts().clone();
			b.relabel(ctx.scene, &fonts, &s.label_style);
		}
	};
	w.on.mouse_up += |s, ctx, _| {
		if let Some(i) = s.pressed.take() {
			let color = if s.hovered == Some(i) { HOVER } else { IDLE };
			ctx.scene[s.buttons[i].background].paint = color.into();
		}
	};
	w.on.key_down += |_, ctx, key| {
		if key.key == Key::Escape {
			ctx.close();
		}
	};

	// After the listeners above changed the scene: what the window is about
	// to redraw. Nothing, when the input changed nothing.
	w.on.frame += |s, ctx| {
		let damage = ctx.canvas.pending_damage(ctx.scene);
		if damage.is_empty() {
			return;
		}
		s.renders += 1;
		let size = ctx.size();
		let share = damage.area() / (size.width as f64 * size.height as f64) * 100.0;
		let text = format!(
			"redraw #{}: {} rect{}, {:.0}% of the window (plus this line)",
			s.renders,
			damage.rects().len(),
			if damage.rects().len() == 1 { "" } else { "s" },
			share
		);
		ctx.scene[s.status].layout = TextLayout::new(ctx.gpu().fonts(), &text, &s.status_style);
	};

	Ui {
		buttons,
		hovered: None,
		pressed: None,
		status,
		status_style,
		label_style,
		renders: 0,
	}
}

impl Ui {
	/// Move the hover highlight; only the buttons whose look changes are touched.
	fn hover(&mut self, scene: &mut Scene, hovered: Option<usize>) {
		if hovered == self.hovered {
			return;
		}
		for (i, color) in [(self.hovered, IDLE), (hovered, HOVER)] {
			if let Some(i) = i
				&& self.pressed != Some(i)
			{
				scene[self.buttons[i].background].paint = color.into();
			}
		}
		self.hovered = hovered;
	}
}

impl Button {
	/// Show the count, centred on the button.
	fn relabel(&mut self, scene: &mut Scene, fonts: &Fonts, style: &TextStyle) {
		let layout = TextLayout::new(fonts, &format!("{}: {}", self.name, self.count), style);
		let size = layout.size();
		let center = self.rect.center();
		let label = &mut scene[self.label];
		label.layout = layout;
		label.transform = Affine::IDENTITY.translate(center.x - size.width / 2.0, center.y - size.height / 2.0);
	}
}
