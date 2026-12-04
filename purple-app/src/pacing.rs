//! When a window draws its next frame. All pacing decisions live in
//! [`next_frame`]; the window and the runner only carry them out.

use std::time::Duration;

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub(crate) use std::time::Instant;
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
pub(crate) use web_time::Instant;

/// How often a window draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Redraw {
	/// Only on input, resize, or [`WindowContext::request_redraw`](super::WindowContext::request_redraw).
	OnDemand,
	/// As often as the display allows (every refresh with vsync on, as fast
	/// as possible with it off).
	Continuous,
	/// At most this many frames per second. With vsync on, frames still
	/// wait for the display, so the rate also can't exceed its refresh rate.
	TargetFps(f64),
}

/// When the surface had nothing to draw on (timed out, occluded, or a
/// validation error), try again after this long rather than right away,
/// so a hidden window doesn't spin.
pub(crate) const UNAVAILABLE_RETRY: Duration = Duration::from_millis(100);

/// What a window should do after a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Wake {
	/// Draw again as soon as the platform allows.
	Now,
	/// Draw again at this time.
	At(Instant),
	/// Draw only when something asks for it: input (on demand), a resize,
	/// `request_redraw`, or the window becoming visible.
	OnRequest,
}

/// The window's state that pacing depends on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PacingState {
	pub(crate) redraw: Redraw,
	/// The platform said the window can't be seen (`WindowEvent::Occluded`).
	/// It says so again when it can, so nothing needs to be drawn until then.
	pub(crate) occluded: bool,
	/// The last frame couldn't be shown: no surface texture was available.
	pub(crate) unavailable: bool,
	/// When the last frame started.
	pub(crate) last_frame: Instant,
}

/// When to draw the next frame, decided right after a frame.
pub(crate) fn next_frame(state: PacingState, now: Instant) -> Wake {
	if state.occluded {
		return Wake::OnRequest;
	}
	if state.unavailable {
		// Retried in every mode, so an on-demand window still shows its
		// latest frame once it can.
		return Wake::At(now + UNAVAILABLE_RETRY);
	}
	match state.redraw {
		Redraw::OnDemand => Wake::OnRequest,
		Redraw::Continuous => Wake::Now,
		Redraw::TargetFps(fps) if fps.is_finite() && fps > 0.0 => {
			let at = state.last_frame + Duration::from_secs_f64(1.0 / fps);
			if at <= now { Wake::Now } else { Wake::At(at) }
		}
		// No limit: as often as possible.
		Redraw::TargetFps(fps) if fps == f64::INFINITY => Wake::Now,
		// Zero, negative or NaN: there is no rate to keep.
		Redraw::TargetFps(_) => Wake::OnRequest,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn state(redraw: Redraw, last_frame: Instant) -> PacingState {
		PacingState {
			redraw,
			occluded: false,
			unavailable: false,
			last_frame,
		}
	}

	#[test]
	fn continuous_draws_right_away() {
		let now = Instant::now();
		assert_eq!(next_frame(state(Redraw::Continuous, now), now), Wake::Now);
	}

	#[test]
	fn on_demand_waits_for_a_request() {
		let now = Instant::now();
		assert_eq!(next_frame(state(Redraw::OnDemand, now), now), Wake::OnRequest);
	}

	#[test]
	fn target_fps_waits_one_interval_from_the_frame_start() {
		let start = Instant::now();
		let now = start + Duration::from_millis(5);
		assert_eq!(
			next_frame(state(Redraw::TargetFps(50.0), start), now),
			Wake::At(start + Duration::from_millis(20))
		);
	}

	#[test]
	fn target_fps_draws_now_when_already_late() {
		let start = Instant::now();
		let now = start + Duration::from_millis(30);
		assert_eq!(next_frame(state(Redraw::TargetFps(50.0), start), now), Wake::Now);
	}

	#[test]
	fn unusable_target_fps() {
		let now = Instant::now();
		assert_eq!(next_frame(state(Redraw::TargetFps(0.0), now), now), Wake::OnRequest);
		assert_eq!(next_frame(state(Redraw::TargetFps(-5.0), now), now), Wake::OnRequest);
		assert_eq!(
			next_frame(state(Redraw::TargetFps(f64::NAN), now), now),
			Wake::OnRequest
		);
		assert_eq!(next_frame(state(Redraw::TargetFps(f64::INFINITY), now), now), Wake::Now);
	}

	#[test]
	fn occluded_waits_in_every_mode() {
		let now = Instant::now();
		for redraw in [Redraw::Continuous, Redraw::OnDemand, Redraw::TargetFps(60.0)] {
			let s = PacingState {
				occluded: true,
				unavailable: true,
				..state(redraw, now)
			};
			assert_eq!(next_frame(s, now), Wake::OnRequest, "{redraw:?}");
		}
	}

	#[test]
	fn unavailable_surface_retries_later_in_every_mode() {
		let now = Instant::now();
		for redraw in [Redraw::Continuous, Redraw::OnDemand, Redraw::TargetFps(60.0)] {
			let s = PacingState {
				unavailable: true,
				..state(redraw, now)
			};
			assert_eq!(next_frame(s, now), Wake::At(now + UNAVAILABLE_RETRY), "{redraw:?}");
		}
	}
}
