//! A track's beats, as places in its file: how long one is, which is nearest, and where a playhead
//! goes to be as far through its beat as another track's.
//!
//! Pure. The band draws the grid (`ui::rhythm`), and Sync., the cue points and the loops land on
//! it, so none of them works out a beat of its own (PLAN Q105).

use std::time::Duration;

/// A track's beat grid: how fast, and where a bar starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
	/// After any correction (PLAN §14d), so the grid agrees with the number the panel shows.
	pub bpm: f32,
	pub downbeat: Duration,
}

/// How long a beat is, in seconds. `None` for a tempo that has none: zero, negative, not a number.
fn period(bpm: f32) -> Option<f64> {
	Some(60.0 / f64::from(bpm)).filter(|period| period.is_finite() && *period > 0.0)
}

/// How long a beat is, which a loop is counted in (Q101). A tempo is enough: a track whose downbeat
/// the scan could not tell has beats all the same.
pub fn beat(bpm: f32) -> Option<Duration> {
	Duration::try_from_secs_f64(period(bpm)?).ok()
}

impl Grid {
	/// Every beat between two moments of the file, as `(time, is the first of a bar)`.
	///
	/// Counted from the downbeat in both directions, so the beats before it — the first bar of a
	/// track often starts a beat or three in — are on the grid too, and a bar is every fourth one
	/// either way. Nothing before the file's start: there is no music there to mark.
	pub fn beats(self, from: f64, to: f64) -> Vec<(f64, bool)> {
		let Some(period) = period(self.bpm) else {
			return Vec::new();
		};
		let downbeat = self.downbeat.as_secs_f64();
		let first = ((from - downbeat) / period).ceil() as i64;
		let last = ((to - downbeat) / period).floor() as i64;
		(first..=last)
			.map(|beat| (downbeat + beat as f64 * period, beat.rem_euclid(4) == 0))
			.filter(|(time, _)| *time >= 0.0)
			.collect()
	}

	/// The beat nearest `at`, which is `at` itself for a grid with no beats.
	pub fn nearest(self, at: Duration) -> Duration {
		self.aligned(at, self, self.downbeat).unwrap_or(at)
	}

	/// Where a playhead at `at` goes so its beats fall on another track's, whose playhead is at
	/// `other_at` (Q94): the place nearest `at` that is as far through its beat as the other is
	/// through its own. So never more than half a beat away, and never before the file's start —
	/// a beat later instead. Each track's place is in its own file's time, and a beat is a beat at
	/// any rate, so the rates do not come into it.
	///
	/// `None` for a grid with no period to count in, which the caller takes as "do not seek".
	pub fn aligned(self, at: Duration, other: Self, other_at: Duration) -> Option<Duration> {
		let (own, theirs) = (period(self.bpm)?, period(other.bpm)?);
		let through = |grid: Self, at: Duration, period: f64| {
			(at.as_secs_f64() - grid.downbeat.as_secs_f64()) / period
		};

		let wanted = through(other, other_at, theirs).rem_euclid(1.0);
		let beats = (through(self, at, own) - wanted).round() + wanted;
		let to = self.downbeat.as_secs_f64() + beats * own;
		Duration::try_from_secs_f64(if to < 0.0 { to + own } else { to }).ok()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_fourth_beat_from_the_downbeat_starts_a_bar_both_ways() {
		// Arrange: 120 BPM, a beat every half second, the first bar starting 1.25 s in.
		let grid = Grid {
			bpm: 120.0,
			downbeat: Duration::from_millis(1250),
		};

		// Act: from the top of the file to 3.3 s.
		let found = grid.beats(-1.0, 3.3);

		// Assert: the beats before the downbeat are there and belong to the bar before it, and
		// nothing is placed before the file starts.
		assert_eq!(
			found,
			[
				(0.25, false),
				(0.75, false),
				(1.25, true),
				(1.75, false),
				(2.25, false),
				(2.75, false),
				(3.25, true),
			]
		);
	}

	#[test]
	fn sync_lands_on_the_other_tracks_beat_within_half_a_beat() {
		// Arrange: a 120 against a 128 with its first bar 200 ms in — two different periods and
		// two different grids, which is the case Sync. meets.
		let own = Grid {
			bpm: 120.0,
			downbeat: Duration::ZERO,
		};
		let other = Grid {
			bpm: 128.0,
			downbeat: Duration::from_millis(200),
		};
		let phase = |grid: Grid, at: Duration| {
			((at.as_secs_f64() - grid.downbeat.as_secs_f64()) * f64::from(grid.bpm) / 60.0)
				.rem_euclid(1.0)
		};

		for (at, other_at) in [(10.1, 30.0), (10.4, 30.0), (61.9, 5.3), (0.05, 28.746_875)] {
			let (at, other_at) = (
				Duration::from_secs_f64(at),
				Duration::from_secs_f64(other_at),
			);

			// Act
			let to = own
				.aligned(at, other, other_at)
				.expect("both grids have a tempo");

			// Assert: as far through its beat as the other is through its own, and the nearest
			// such place — half a beat at 120 is 250 ms. (0.05, 28.75) wants a place 50 ms
			// *before* the file's start, so it lands a beat later instead, still in phase.
			let slip = (phase(own, to) - phase(other, other_at)).abs();
			assert!(
				slip.min(1.0 - slip) < 1e-6,
				"{to:?} is {slip} of a beat out"
			);
			if at.as_secs_f64() > 0.25 {
				assert!(
					(to.as_secs_f64() - at.as_secs_f64()).abs() <= 0.25,
					"{at:?} → {to:?}"
				);
			} else {
				assert!(
					(to.as_secs_f64() - 0.45).abs() < 1e-6,
					"a beat after -50 ms: {to:?}"
				);
			}
		}

		// Already in phase, it stays exactly where it is — a Sync. pressed twice does not move.
		let at = Duration::from_millis(10_300);
		let again = own
			.aligned(at, own, Duration::from_millis(50_300))
			.expect("a tempo");
		assert!(
			(again.as_secs_f64() - at.as_secs_f64()).abs() < 1e-9,
			"{again:?}"
		);

		// And a grid with no period to count in asks for no seek rather than a NaN one, which
		// `Duration` would panic on.
		let broken = Grid {
			bpm: f32::NAN,
			..own
		};
		assert_eq!(broken.aligned(at, other, at), None);
		assert_eq!(own.aligned(at, Grid { bpm: 0.0, ..other }, at), None);
	}

	#[test]
	fn a_grid_with_no_tempo_marks_nothing() {
		// Arrange / Act / Assert: a period that is not a number must not become a loop over it.
		for bpm in [0.0, -120.0, f32::NAN] {
			let grid = Grid {
				bpm,
				downbeat: Duration::ZERO,
			};
			assert!(grid.beats(0.0, 10.0).is_empty(), "{bpm} BPM");
		}
	}

	#[test]
	fn a_place_goes_to_its_nearest_beat_and_a_beat_is_as_long_as_the_tempo_says() {
		// Arrange: 120 BPM, a beat every half second from 1.25 s.
		let grid = Grid {
			bpm: 120.0,
			downbeat: Duration::from_millis(1250),
		};

		// Act / Assert: either way, before the downbeat too, and never before the file's start.
		for (at, nearest) in [(1_300, 1_250), (2_600, 2_750), (400, 250), (10, 250)] {
			let found = grid.nearest(Duration::from_millis(at));
			let expected = Duration::from_millis(nearest);
			assert!(found.abs_diff(expected) < Duration::from_micros(1), "{at}");
		}
		assert_eq!(beat(120.0), Some(Duration::from_millis(500)));

		// No tempo, no beat: the place stays, and there is nothing to count a loop in.
		for bpm in [0.0, -120.0, f32::NAN, f32::INFINITY] {
			let at = Duration::from_millis(1_300);
			assert_eq!(Grid { bpm, ..grid }.nearest(at), at, "{bpm} BPM");
			assert_eq!(beat(bpm), None, "{bpm} BPM");
		}
	}
}
