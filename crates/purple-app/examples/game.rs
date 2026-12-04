//! A small game drawn the immediate way: comets fall, you dodge them.
//!
//! - The world is an **immediate layer**, rebuilt every frame from the
//!   game's state, so nothing can be left behind on screen.
//! - The starfield is `cached` on the window size: drawn once, then moved
//!   into each new build. Each comet is `keyed` by its id, so the rock shape
//!   `cached` inside it is built once per comet, wherever it is in the list.
//! - The score is a **retained** text node over the layer: both kinds mix in
//!   one scene.
//! - P pauses: the world gets an effect (dimmed, grey) and isn't rebuilt,
//!   so its effect layer is rendered once and reused while paused.
//!
//! Arrows or WASD move, P pauses, R restarts, Esc quits.
//! Set PURPLE_EXIT_AFTER_FRAMES=n to quit automatically (used for testing).

use purple_app::prelude::*;

const DIM: &str = "
fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
	let c = source_sample(uv);
	let grey = dot(c.rgb, vec3f(0.299, 0.587, 0.114));
	return vec4f(mix(c.rgb, vec3f(grey), 0.8) * 0.45, c.a);
}";

const SHIP_SPEED: f64 = 320.0;
const SHIP_RADIUS: f64 = 12.0;

fn window_conf() -> WindowConfig {
	WindowConfig::new()
		.with_title("purple: game (arrows/WASD, P pause, R restart)")
		.with_size(800, 600)
}

/// The window's state: the whole game.
struct Game {
	world: Layer,
	hud: NodeId<Text>,
	hud_style: TextStyle,
	dim: Effect,
	ship: Point,
	comets: Vec<Comet>,
	next_id: u64,
	spawn_in: f64,
	time: f64,
	best: f64,
	over: bool,
	paused: bool,
	/// xorshift state: no global random source.
	seed: u64,
	frames: u64,
}

struct Comet {
	id: u64,
	pos: Point,
	vel: Vec2,
	radius: f64,
	spin: f64,
}

#[purple_app::application(window_conf)]
fn game(w: &mut WindowSetup<Game>) -> Game {
	let world = w.scene.immediate(w.scene.root());
	let hud_style = TextStyle::new(18.0, Color::WHITE);
	let hud = w.scene.add(
		w.scene.root(),
		Text::new(w.gpu().fonts(), "", &hud_style).with_transform(Affine::IDENTITY.translate(16, 12)),
	);
	w.canvas.set_background(Color::rgb(8, 6, 20));

	w.on.key_down += |s, ctx, key| match key.key {
		Key::Escape => ctx.app().exit(),
		Key::KeyP if !key.repeat && !s.over => {
			s.paused = !s.paused;
			let effects = &mut ctx.scene[s.world].effects;
			effects.clear();
			if s.paused {
				effects.push(LayerEffect::new(&s.dim, &()));
			}
		}
		Key::KeyR if !key.repeat => {
			s.restart(ctx.size().to_f64());
			ctx.scene[s.world].effects.clear();
		}
		_ => {}
	};

	w.on.frame += |s, ctx| {
		s.frames += 1;
		if exit_after().is_some_and(|limit| s.frames >= limit) {
			println!("{} frames, last frame {:.1} fps", s.frames, ctx.fps());
			ctx.app().exit();
		}
		let size = ctx.size().to_f64();
		if !s.paused && !s.over {
			s.update(ctx.input, ctx.delta().min(0.05), size);
			s.draw(ctx.scene, size);
		}
		let text = if s.over {
			format!("hit after {:.1}s · best {:.1}s · R to play again", s.time, s.best)
		} else if s.paused {
			format!("{:.1}s · paused · P to go on", s.time)
		} else {
			format!("{:.1}s · best {:.1}s · {:.0} fps", s.time, s.best, ctx.fps())
		};
		ctx.scene[s.hud].layout = TextLayout::new(ctx.gpu().fonts(), &text, &s.hud_style);
	};

	let mut game = Game {
		world,
		hud,
		hud_style,
		dim: Effect::new(w.gpu(), DIM).unwrap(),
		ship: Point::ZERO,
		comets: Vec::new(),
		next_id: 0,
		spawn_in: 0.0,
		time: 0.0,
		best: 0.0,
		over: false,
		paused: false,
		seed: 0x9e37_79b9_7f4a_7c15,
		frames: 0,
	};
	game.restart(w.size().to_f64());
	game
}

impl Game {
	fn restart(&mut self, size: Dimensions<f64>) {
		self.ship = Point::new(size.width / 2.0, size.height - 60.0);
		self.comets.clear();
		self.spawn_in = 0.5;
		self.time = 0.0;
		self.over = false;
		self.paused = false;
	}

	/// A number in 0..1.
	fn random(&mut self) -> f64 {
		self.seed ^= self.seed << 13;
		self.seed ^= self.seed >> 7;
		self.seed ^= self.seed << 17;
		(self.seed >> 11) as f64 / (1u64 << 53) as f64
	}

	fn update(&mut self, input: &Input, dt: f64, size: Dimensions<f64>) {
		self.time += dt;
		// Polled input: held keys move the ship smoothly.
		let held = |keys: [Key; 2]| keys.iter().any(|&k| input.key(k).down) as i32 as f64;
		let dir = Vec2::new(
			held([Key::ArrowRight, Key::KeyD]) - held([Key::ArrowLeft, Key::KeyA]),
			held([Key::ArrowDown, Key::KeyS]) - held([Key::ArrowUp, Key::KeyW]),
		);
		self.ship += dir * SHIP_SPEED * dt;
		self.ship.x = self.ship.x.clamp(SHIP_RADIUS, (size.width - SHIP_RADIUS).max(SHIP_RADIUS));
		self.ship.y = self.ship.y.clamp(SHIP_RADIUS, (size.height - SHIP_RADIUS).max(SHIP_RADIUS));

		// More comets, faster, as time goes on.
		self.spawn_in -= dt;
		if self.spawn_in <= 0.0 {
			self.spawn_in = (0.6 - self.time * 0.01).max(0.15) * (0.5 + self.random());
			let radius = 10.0 + 22.0 * self.random();
			let comet = Comet {
				id: self.next_id,
				pos: Point::new(self.random() * size.width, -radius),
				vel: Vec2::new(60.0 * (self.random() - 0.5), 120.0 + 80.0 * self.random() + self.time * 4.0),
				radius,
				spin: self.random() - 0.5,
			};
			self.next_id += 1;
			self.comets.push(comet);
		}
		for comet in &mut self.comets {
			comet.pos += comet.vel * dt;
		}
		self.comets.retain(|c| c.pos.y < size.height + c.radius);

		let ship = self.ship;
		if self
			.comets
			.iter()
			.any(|c| (c.pos - ship).length() < c.radius * 0.85 + SHIP_RADIUS)
		{
			self.over = true;
			self.best = self.best.max(self.time);
		}
	}

	/// Rebuild the world layer from the state.
	fn draw(&self, scene: &mut Scene, size: Dimensions<f64>) {
		let mut g = scene.draw(self.world);
		g.cached(&(size.width as u32, size.height as u32), stars);
		for comet in &self.comets {
			let place = Affine::IDENTITY
				.translate(comet.pos.x, comet.pos.y)
				.rotate(self.time * comet.spin * 3.0);
			g.keyed(comet.id, |g| {
				g.transformed(place, |g| g.cached(&(comet.radius as u32, comet.id), rock));
			});
		}
		let (x, y) = (self.ship.x, self.ship.y);
		let mut ship = BezPath::new();
		ship.move_to((x, y - 16.0));
		ship.line_to((x + 12.0, y + 12.0));
		ship.line_to((x, y + 6.0));
		ship.line_to((x - 12.0, y + 12.0));
		ship.close_path();
		g.fill(&ship, Color::rgb(120, 220, 255));
		g.fill(&circle(x, y + 12.0, 4.0 + 2.0 * (self.time * 30.0).sin().abs()), Color::rgb(255, 170, 60));
	}
}

/// The starfield for a window size: drawn only when the size changes.
fn stars(g: &mut Builder<'_>, &(width, height): &(u32, u32)) {
	let mut seed = 12345u32;
	let mut next = || {
		seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
		(seed >> 8) as f64 / (1u32 << 24) as f64
	};
	for _ in 0..(width as u64 * height as u64 / 2500) {
		let (x, y, r) = (next() * width as f64, next() * height as f64, 0.5 + next());
		let v = (120.0 + 135.0 * next()) as u8;
		g.fill(&circle(x, y, r), Color::rgb(v, v, v.saturating_add(20)));
	}
}

/// A comet's rock, around (0, 0): a jagged outline from its radius and id.
fn rock(g: &mut Builder<'_>, &(radius, id): &(u32, u64)) {
	let radius = radius as f64;
	let mut path = BezPath::new();
	let corners = 9;
	for i in 0..corners {
		let angle = i as f64 / corners as f64 * std::f64::consts::TAU;
		let bump = 0.75 + 0.25 * ((id as f64 * 1.7 + i as f64 * 2.3).sin() * 0.5 + 0.5);
		let point = (angle.cos() * radius * bump, angle.sin() * radius * bump);
		if i == 0 {
			path.move_to(point);
		} else {
			path.line_to(point);
		}
	}
	path.close_path();
	g.fill(&path, Color::rgb(150, 110, 90));
	g.stroke(&path, Color::rgb(210, 170, 140), &Stroke::new(2.0));
	g.fill(&circle(radius * 0.25, -radius * 0.2, radius * 0.2), Color::rgb(110, 80, 66));
}

fn exit_after() -> Option<u64> {
	std::env::var("PURPLE_EXIT_AFTER_FRAMES").ok()?.parse().ok()
}
