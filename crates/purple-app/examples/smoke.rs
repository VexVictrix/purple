//! Automated window checks: opens several windows that each exercise one
//! behaviour, and a conductor window that checks the results, prints PASS
//! or FAIL for each, and exits with code 1 if any failed.
//!
//! Needs a display (and a GPU, or a software Vulkan driver like lavapipe).
//! Takes a few seconds:
//!
//!     cargo run --example smoke
//!
//! What it can't check (a real keyboard, monitors with different refresh
//! rates, minimising) is in docs/manual-checklist.md.

use std::time::{Duration, Instant};

use purple_app::prelude::*;

/// What the windows report, read by the conductor.
#[derive(Default)]
struct Results {
	init_panic_reported: bool,
	resize_frames: u64,
	resizes: u64,
	mismatched_frames: u64,
	closer_frames: u64,
	opened_from_listener: bool,
	opened_frames: u64,
	pongs: u32,
	target_fps_frames: u64,
	on_demand_frames: u64,
	counters: Vec<u64>,
	shared_total: u64,
}

struct Ping {
	from: WindowId,
}
struct Pong;
struct CountBy(u64);

/// A helper window: smaller than the resize window ever gets (at least
/// 200x150), so it can't cover it. Wayland compositors (GNOME's, for one)
/// send no frame callbacks to a fully covered window, so a covered window
/// stops drawing, which is right, but would stall the resize check.
fn small(title: &str) -> WindowConfig {
	WindowConfig::new().with_title(title).with_size(160, 120)
}

/// Run at least this long, so throttled windows have something to measure.
const RUN_FOR: Duration = Duration::from_secs(3);
/// Give up (and fail) if the conductor hasn't finished by then.
const TIMEOUT: Duration = Duration::from_secs(60);

fn main() {
	let results = Shared::new(Results::default());
	let failed = Shared::new(false);
	let f = failed.clone();
	let ran = Purple::run_with_state(results.clone(), move |app| {
		if let Err(e) = open_all(app, app.state().clone(), f) {
			eprintln!("FAIL  could not open the windows: {e}");
			app.exit();
		}
	});
	if let Err(e) = ran {
		eprintln!("FAIL  purple could not start: {e}");
		std::process::exit(1);
	}
	if failed.get() || results.with(|r| r.resize_frames == 0) {
		std::process::exit(1);
	}
}

fn open_all(
	app: &AppContext<Shared<Results>>,
	results: Shared<Results>,
	failed: Shared<bool>,
) -> purple_app::Result<()> {
	// An initializer that panics: create_window reports it as an error.
	let init_panics = app.create_window(small("smoke: init panics"), |_| panic!("deliberate initializer panic"));
	results.with(|r| r.init_panic_reported = init_panics.is_err());

	let r = results.clone();
	let resize = app.create_window(
		WindowConfig::new().with_title("smoke: resize").with_size(640, 480),
		move |w| resize_window(w, r),
	)?;

	let panicker = app.create_window(small("smoke: panics"), |w| {
		let mut frames = 0;
		w.on.frame += move |_, _| {
			frames += 1;
			if frames == 5 {
				panic!("deliberate listener panic");
			}
		};
	})?;

	let r = results.clone();
	let closer = app.create_window(small("smoke: closes itself"), move |w| {
		let mut frames = 0;
		w.on.frame += move |_, ctx| {
			frames += 1;
			r.with(|r| r.closer_frames = frames);
			if frames == 10 {
				ctx.close();
			}
		};
	})?;

	let echo = app.create_window(small("smoke: echo"), |w| {
		*w.on.message::<Ping>() += |_, ctx, ping| {
			ctx.app().window(ping.from).send(Pong);
		};
	})?;

	let r = results.clone();
	app.create_window(small("smoke: 20 fps").with_redraw(Redraw::TargetFps(20.0)), move |w| {
		w.on.frame += move |_, ctx| {
			r.with(|r| r.target_fps_frames += 1);
			ctx.canvas.set_background(Color::BLACK);
		};
	})?;

	let r = results.clone();
	app.create_window(small("smoke: on demand").with_redraw(Redraw::OnDemand), move |w| {
		w.on.frame += move |_, ctx| {
			r.with(|r| r.on_demand_frames += 1);
			ctx.canvas.set_background(Color::BLACK);
		};
	})?;

	// Both counters receive two listeners, with independent window state.
	for delta in [1, 4] {
		let id = app.create_window_inferred(small("smoke: counter"), counter)?;
		app.window(id).send(CountBy(delta));
	}

	let handles = Handles {
		resize,
		panicker,
		closer,
		echo,
	};
	app.create_window(small("smoke: conductor"), move |w| {
		conductor(w, handles, results, failed)
	})?;
	Ok(())
}

#[purple_app::window]
fn counter(w: &mut WindowSetup<(), Shared<Results>>) {
	#[state]
	let mut count = 0u64;
	#[state]
	let step = {
		let one = std::rc::Rc::new(1);
		move |delta| *one + delta
	};

	*w.on.message::<CountBy>() += |_, message| count += step(message.0);
	*w.on.message::<CountBy>() += |ctx, _| {
		ctx.app().state().with(|results| {
			results.counters.push(count);
			results.shared_total += count;
		});
		ctx.close();
	};
}

/// Resizes itself every frame and counts frames whose canvas doesn't match
/// the window (the resize example's check). Its state: the time.
fn resize_window(w: &mut WindowSetup<f64, Shared<Results>>, results: Shared<Results>) -> f64 {
	let counter = results.clone(); // two listeners use it: each gets its own handle
	w.on.resized += move |_, _| counter.with(|r| r.resizes += 1);
	w.on.frame += move |t, ctx| {
		let canvas = ctx.size();
		let window = ctx.window_size();
		results.with(|r| {
			r.resize_frames += 1;
			if (canvas.width, canvas.height) != (window.width, window.height) {
				r.mismatched_frames += 1;
			}
		});
		*t += ctx.delta().min(0.1);
		let width = 400.0 + 200.0 * (*t * 1.3).sin();
		let height = 300.0 + 150.0 * (*t * 1.9).cos();
		ctx.window().set_size(width as u32, height as u32);
		ctx.canvas.set_background(Color::rgb(24, 16, 36));
	};
	0.0
}

#[derive(Clone, Copy)]
struct Handles {
	resize: WindowId,
	panicker: WindowId,
	closer: WindowId,
	echo: WindowId,
}

/// Runs the checks. Everything it keeps is used by one listener, which owns it.
fn conductor(
	w: &mut WindowSetup<(), Shared<Results>>,
	windows: Handles,
	results: Shared<Results>,
	failed: Shared<bool>,
) {
	let started = Instant::now();
	let mut frames = 0u64;
	let mut opened: Option<WindowId> = None;

	let pongs = results.clone(); // two listeners use it: each gets its own handle
	*w.on.message::<Pong>() += move |_, _, _| pongs.with(|r| r.pongs += 1);

	w.on.frame += move |_, ctx| {
		frames += 1;
		ctx.canvas.set_background(Color::BLACK);
		if frames == 3 {
			// Open a window from inside a listener.
			let r = results.clone();
			let id = ctx.create_window(small("smoke: opened from a listener"), move |w| {
				w.on.frame += move |_, ctx| {
					r.with(|r| r.opened_frames += 1);
					ctx.canvas.set_background(Color::BLACK);
				};
			});
			results.with(|r| r.opened_from_listener = id.is_ok());
			opened = id.ok();
		}
		if frames == 5 {
			ctx.app().window(windows.echo).send(Ping { from: ctx.id() });
		}

		let elapsed = started.elapsed();
		let enough = results.with(|r| r.resize_frames >= 60 && r.closer_frames >= 10 && r.counters.len() == 2);
		if (elapsed < RUN_FOR || !enough) && elapsed < TIMEOUT {
			return;
		}

		let app = ctx.app();
		let seconds = elapsed.as_secs_f64();
		let checks = results.with(|r| {
			let mut counters = r.counters.clone();
			counters.sort_unstable();
			vec![
				(
					"two windows keep independent counts and contribute to one app total",
					counters == [2, 5] && r.shared_total == 7,
				),
				("an initializer's panic is returned as an error", r.init_panic_reported),
				(
					"resizing: canvas matches the window every frame",
					r.resizes >= 10 && r.mismatched_frames == 0,
				),
				(
					"a panicking listener closes only its window",
					!app.is_open(windows.panicker) && app.is_open(windows.resize),
				),
				(
					"a window that closes itself is gone, the others keep running",
					!app.is_open(windows.closer) && r.closer_frames == 10,
				),
				(
					"a window opened from a listener runs",
					r.opened_from_listener && opened.is_some_and(|id| app.is_open(id)) && r.opened_frames > 0,
				),
				("a message gets its reply", r.pongs == 1),
				(
					"Redraw::TargetFps(20) is throttled",
					r.target_fps_frames >= 3 && (r.target_fps_frames as f64) <= 20.0 * seconds * 1.25 + 5.0,
				),
				(
					"Redraw::OnDemand draws only when asked",
					(1..=10).contains(&r.on_demand_frames),
				),
			]
		});
		results.with(|r| {
			println!(
				"ran {seconds:.1}s: resize window {} frames, {} resizes, {} mismatched; 20 fps window {} frames; \
				 on-demand window {} frames",
				r.resize_frames, r.resizes, r.mismatched_frames, r.target_fps_frames, r.on_demand_frames
			)
		});
		if elapsed >= TIMEOUT {
			println!("FAIL  finished within {}s", TIMEOUT.as_secs());
			failed.set(true);
		}
		for (name, ok) in &checks {
			println!("{}  {name}", if *ok { "PASS" } else { "FAIL" });
		}
		if checks.iter().any(|(_, ok)| !ok) {
			failed.set(true);
		}
		app.exit();
	};
}
