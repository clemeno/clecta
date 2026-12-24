//! The band above the players and the mixer (PLAN §14f): each player's rhythm close up,
//! scrolling past one shared playhead, with its beats and bars marked.
//!
//! What it is for is a comparison the two strips in the panels cannot make. They show a whole
//! track each, six hundred pixels apart, at whatever scale fits it; this shows the same few
//! seconds of *both*, one above the other, at one scale — so two kicks that land together line
//! up, and two that do not are visibly apart, and which way.
//!
//! The scale is **real time**, not the file's: a player running at 104 % passes 4.16 seconds
//! of its file under the playhead in four seconds, so its beats are drawn closer together.
//! That is the whole point of the band — two tracks at different tempi, matched with the rate
//! sliders, show matched spacing here — and it is why `Lane` carries the rate.
//!
//! A picture, drawn with the strip's `fill_quad` (`ui/waveform.rs`), and one gesture: a press
//! on a playing lane holds that player still, like a hand on a record (Q95). The release is the
//! app's to catch, wherever the pointer has gone by then.
//!
//! It moves on its own, every frame the screen shows, rather than on the app's 20 Hz tick
//! (Q96): the one state it keeps is where each lane's playhead was last drawn, see `follow`.

use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::{Element, Event, Length, Rectangle, Size, Theme, mouse, window};

use crate::stretch::Shared;

use crate::deck::{DeckId, Loop};
use crate::settings::CuePoints;
use crate::ui::player_theme;
use crate::ui::waveform::{LOOP_TINT, POINT};
use crate::waveform::RHYTHM_STEP;

/// The band's height: two lanes and the gap between them.
pub const HEIGHT: f32 = 2.0 * LANE + GAP;

/// One lane's height. Enough for a kick to stand clearly taller than what is between kicks,
/// and small enough that the band costs the players below it less than a queue row or two.
pub const LANE: f32 = 34.0;

/// The gap between the two lanes.
pub const GAP: f32 = 4.0;

/// How much real time the band shows either side of the playhead, in seconds.
///
/// Four: about six beats each way at 90 BPM and eight at 128 — enough to see a drift coming a
/// bar ahead, few enough that one beat is still forty-odd pixels wide in a window of a
/// thousand, which is what lets two kicks a sixteenth apart be seen to be apart.
const WINDOW: f64 = 4.0;

/// The slowest rate the band will draw at. A slider at zero is a pause, and its lane would
/// otherwise divide by it; this slow, four seconds of output is a fifth of a second of file,
/// which reads as "stopped" without being a special case.
const MIN_RATE: f64 = 0.05;

/// The gap kept between a lane's loudest bar and its edges, like the strip's (PLAN Q73).
const PADDING: f32 = 1.0;

/// Widths, in pixels: the shared playhead, a bar line, a beat tick.
const PLAYHEAD: f32 = 2.0;
const BAR_LINE: f32 = 2.0;
const BEAT_TICK: f32 = 1.0;

/// The narrowest a loop is drawn, in pixels. The shortest are two (Q103), and the playhead going
/// round in one would hide it.
const LOOP: f32 = 3.0 * PLAYHEAD;

/// How far a beat tick reaches in from each edge of its lane, as a fraction of the lane. A bar
/// line runs the lane's full height; a beat is marked at the edges only, so the loudness it
/// sits on stays readable between the two halves of the mark.
const TICK: f32 = 0.22;

/// A track's beat grid, as the band needs it: how fast, and where a bar starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
	/// After any correction (PLAN §14d), so the grid agrees with the number the panel shows.
	pub bpm: f32,
	pub downbeat: Duration,
}

/// One player's lane: what to draw, and where the playhead is in it.
#[derive(Debug, Clone, Copy)]
pub struct Lane<'a> {
	/// The loudness every `RHYTHM_STEP`, empty for an empty player or a scan still running.
	pub envelope: &'a [u8],
	/// The playhead as of the last tick, drawn when there is no `clock` to read.
	pub position: Duration,
	/// The player's rate slider: how many seconds of file pass in one second of output.
	pub rate: f32,
	pub grid: Option<Grid>,
	/// The track's cue points and the loop it is going round, marked as on the strip (Q100, Q101).
	pub points: CuePoints,
	pub looping: Option<Loop>,
	/// The player has a track, so its lane can be grabbed (Q95, Q97).
	pub loaded: bool,
	/// The audio is actually running — playing, and neither held nor at the slider's pause
	/// end — so the drawn playhead moves between readings (Q96).
	pub running: bool,
	/// The player's live playhead and rate, read every frame (Q96). `None` with no device.
	pub clock: Option<&'a Shared>,
}

impl Lane<'_> {
	/// Whether the drawn playhead moves on by itself between readings (Q96). Not round a loop so
	/// short (Q103) that going back to its start is less than `SNAP` and a reading's lag: that
	/// would pass for an error to glide out of, and the playhead be drawn past the loop's end.
	fn glides(&self) -> bool {
		self.running
			&& self
				.looping
				.is_none_or(|looping| looping.length().as_secs_f64() >= 2.0 * SNAP)
	}
}

/// Both lanes, Player 1 above Player 2, what a press on one says, and where a drag let go.
struct Band<'a, Message> {
	lanes: [Lane<'a>; 2],
	on_hold: Box<dyn Fn(DeckId) -> Message + 'a>,
	on_scrub: Box<dyn Fn(DeckId, Duration) -> Message + 'a>,
}

/// What the band remembers between frames (Q96): when the last one was, where each lane's
/// playhead was drawn in it, in the file's seconds, and the lane in the hand, if one is (Q97).
#[derive(Default)]
struct State {
	frame: Option<Instant>,
	shown: [Option<f64>; 2],
	drag: Option<Drag>,
}

/// A lane in the hand (Q97): which, where the press was, and the playhead then and now.
#[derive(Clone, Copy)]
struct Drag {
	lane: usize,
	from_x: f32,
	from: f64,
	to: f64,
}

/// Where a lane grabbed with its playhead at `from` has been dragged to, `dx` pixels later
/// (Q97). The music follows the hand at the scale it is drawn at, so a drag to the left brings
/// later music under the playhead, as on a record. Never before the file's start; past its end
/// is the app's to clamp, since the lane does not know how long the file is.
fn dragged(from: f64, dx: f32, width: f32, rate: f32) -> f64 {
	let per_second = f64::from(width) / (2.0 * WINDOW);
	let rate = f64::from(rate).max(MIN_RATE);
	(from - f64::from(dx) / per_second * rate).max(0.0)
}

/// How fast a drawn playhead is pulled onto the audio's own (Q96), as a time constant. The
/// audio thread publishes its playhead in steps of 12 to 23 ms; at 150 ms each step is a
/// fifth of a millisecond on screen, while an error still halves in about a tenth of a second.
const TAU: f64 = 0.15;

/// A gap between the drawn playhead and the audio's past which it jumps rather than glides, in
/// the file's seconds: a seek, a load, a held lane let go. Above the largest step the audio
/// thread publishes in — a 23 ms block at the 208% a held nudge reaches, about 48 ms, which is
/// what a real device on Windows measured (2026-12-19: 48.3 ms, never more than 32 ms apart).
const SNAP: f64 = 0.1;

/// One frame of a running lane's drawn playhead (Q96): `dt` seconds after it was drawn at
/// `shown`, with the audio's own playhead now at `heard` and running at `rate`.
///
/// It moves at the rate first — that is what makes it smooth, since the audio's playhead only
/// moves in steps — and is then pulled a little onto `heard`, by how much of `TAU` the frame
/// took, which is what keeps it accurate. A gap past `SNAP`, or a frame too long after the
/// last to predict from, is a jump instead.
fn follow(shown: f64, heard: f64, rate: f64, dt: f64) -> f64 {
	let predicted = shown + dt * rate;
	let error = heard - predicted;
	if !(0.0..=SNAP).contains(&dt) || error.abs() > SNAP {
		return heard;
	}
	predicted + error * (1.0 - (-dt / TAU).exp())
}

/// The band, ready to drop into the layout.
pub fn view<'a, Message: 'a>(
	lanes: [Lane<'a>; 2],
	on_hold: impl Fn(DeckId) -> Message + 'a,
	on_scrub: impl Fn(DeckId, Duration) -> Message + 'a,
) -> Element<'a, Message> {
	Element::new(Band {
		lanes,
		on_hold: Box::new(on_hold),
		on_scrub: Box::new(on_scrub),
	})
}

/// The lane under a point `y` pixels down from the band's top: the upper one to the middle of
/// the gap, the lower one past it. `None` for a lane with no track, which has nothing to grab.
fn lane_at(lanes: &[Lane<'_>; 2], y: f32) -> Option<DeckId> {
	let index = usize::from(y >= LANE + GAP / 2.0);
	lanes[index].loaded.then_some(DeckId::ALL[index])
}

/// The colours are roles from the palette, like the strip's — and the same roles where the
/// meaning is the same, so the two read as one design: played in the player's `primary`, to come in
/// `secondary`, the playhead in `danger`. A beat tick is the background's stronger shade, at
/// the lane's edges and under the music; a bar line is the text colour at half strength, over
/// it — checked on a screenshot, where a bar line drawn under the music read as a beat tick.
/// Cue points and the loop are the strip's amber, over both.
impl<Message, Renderer> Widget<Message, Theme, Renderer> for Band<'_, Message>
where
	Renderer: renderer::Renderer,
{
	fn size(&self) -> Size<Length> {
		Size::new(Length::Fill, Length::Fixed(HEIGHT))
	}

	fn tag(&self) -> tree::Tag {
		tree::Tag::of::<State>()
	}

	fn state(&self) -> tree::State {
		tree::State::new(State::default())
	}

	/// A left press on a lane grabs it and holds its player (Q95); a move drags it, drawn where
	/// the hand puts it; the release seeks there, once (Q97). One seek and not one per move: each
	/// waits up to 5 ms for the audio thread, and a mouse sends hundreds of moves a second. The
	/// hold's own release is the app's, caught wherever the pointer is.
	///
	/// And each frame, the lanes' playheads moved on (Q96), and the next frame asked for while
	/// either runs. Only a redraw: the app's `view` is not rebuilt for it.
	fn update(
		&mut self,
		tree: &mut Tree,
		event: &Event,
		layout: Layout<'_>,
		cursor: mouse::Cursor,
		_renderer: &Renderer,
		_clipboard: &mut dyn Clipboard,
		shell: &mut Shell<'_, Message>,
		_viewport: &Rectangle,
	) {
		let state = tree.state.downcast_mut::<State>();
		let bounds = layout.bounds();
		match event {
			Event::Window(window::Event::RedrawRequested(now)) => {
				let dt = state.frame.map_or(f64::INFINITY, |then| {
					now.saturating_duration_since(then).as_secs_f64()
				});
				state.frame = Some(*now);
				for (lane, shown) in self.lanes.iter().zip(&mut state.shown) {
					let heard = lane
						.clock
						.map_or(lane.position, Shared::position)
						.as_secs_f64();
					*shown = Some(match (*shown, lane.clock) {
						(Some(was), Some(clock)) if lane.glides() => {
							follow(was, heard, f64::from(clock.rate()), dt)
						}
						_ => heard,
					});
				}
				// A lane in the hand is where the hand put it: the audio is still where it was
				// grabbed, and goes there only at the release.
				if let Some(drag) = state.drag {
					state.shown[drag.lane] = Some(drag.to);
				}
				if self
					.lanes
					.iter()
					.any(|lane| lane.running && lane.clock.is_some())
				{
					shell.request_redraw();
				}
			}
			Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
				if let Some(at) = cursor.position_over(bounds)
					&& let Some(id) = lane_at(&self.lanes, at.y - bounds.y)
				{
					let lane = id.index();
					// From where it is drawn, so the first move does not jump.
					let from = state.shown[lane].unwrap_or(self.lanes[lane].position.as_secs_f64());
					state.drag = Some(Drag {
						lane,
						from_x: at.x,
						from,
						to: from,
					});
					shell.publish((self.on_hold)(id));
					shell.capture_event();
				}
			}
			Event::Mouse(mouse::Event::CursorMoved { position }) => {
				if let Some(drag) = &mut state.drag {
					let lane = self.lanes[drag.lane];
					drag.to = dragged(drag.from, position.x - drag.from_x, bounds.width, lane.rate);
					state.shown[drag.lane] = Some(drag.to);
					// Straight to the audio thread, not through a message (Q98): a scratch is heard
					// as the hand moves, and a message per move would rebuild the whole view for
					// each. The player only listens while its record is under the hand, which the
					// app decides at the press: a paused one's drag is a cue, and silent.
					if let Some(clock) = lane.clock {
						clock.move_hand(drag.to - drag.from);
					}
					shell.request_redraw();
				}
			}
			Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
				// Published before the app's own release, which lets the hold go: a widget's
				// message is handled in the same pass as the event, a subscription's after it.
				if let Some(drag) = state.drag.take()
					&& drag.to != drag.from
					&& let Ok(to) = Duration::try_from_secs_f64(drag.to)
				{
					shell.publish((self.on_scrub)(DeckId::ALL[drag.lane], to));
				}
			}
			_ => {}
		}
	}

	/// A closed hand while a lane is in it, wherever the pointer has wandered; an open one over a
	/// lane that can be grabbed, and nothing over one that cannot.
	fn mouse_interaction(
		&self,
		tree: &Tree,
		layout: Layout<'_>,
		cursor: mouse::Cursor,
		_viewport: &Rectangle,
		_renderer: &Renderer,
	) -> mouse::Interaction {
		if tree.state.downcast_ref::<State>().drag.is_some() {
			return mouse::Interaction::Grabbing;
		}
		let bounds = layout.bounds();
		match cursor.position_over(bounds) {
			Some(at) if lane_at(&self.lanes, at.y - bounds.y).is_some() => mouse::Interaction::Grab,
			_ => mouse::Interaction::None,
		}
	}

	fn layout(
		&mut self,
		_tree: &mut Tree,
		_renderer: &Renderer,
		limits: &layout::Limits,
	) -> layout::Node {
		layout::atomic(limits, Length::Fill, Length::Fixed(HEIGHT))
	}

	fn draw(
		&self,
		tree: &Tree,
		renderer: &mut Renderer,
		theme: &Theme,
		_style: &renderer::Style,
		layout: Layout<'_>,
		_cursor: mouse::Cursor,
		_viewport: &Rectangle,
	) {
		let bounds = layout.bounds();
		let palette = theme.extended_palette();
		let centre = (bounds.width / 2.0).floor();
		let per_second = f64::from(bounds.width) / (2.0 * WINDOW);
		let fill = |renderer: &mut Renderer, rect: Rectangle, colour| {
			renderer.fill_quad(
				renderer::Quad {
					bounds: rect,
					..Default::default()
				},
				colour,
			);
		};

		let shown = tree.state.downcast_ref::<State>().shown;
		for (index, lane) in self.lanes.iter().enumerate() {
			let played = player_theme(DeckId::ALL[index])
				.extended_palette()
				.primary
				.base
				.color;
			let top = bounds.y + index as f32 * (LANE + GAP);
			let middle = top + LANE / 2.0;
			let rate = f64::from(lane.rate).max(MIN_RATE);
			// Where `update` last moved it to, or the tick's before the first frame has been.
			let position = shown[index].unwrap_or(lane.position.as_secs_f64());
			// Where a moment of the file is drawn, in pixels from the band's left edge.
			let place = |time: f64| centre as f64 + (time - position) / rate * per_second;

			renderer.fill_quad(
				renderer::Quad {
					bounds: Rectangle {
						x: bounds.x,
						y: top,
						width: bounds.width,
						height: LANE,
					},
					border: iced::border::rounded(2.0),
					..Default::default()
				},
				palette.background.weakest.color,
			);

			let reach = WINDOW * rate;
			let grid: Vec<(f32, bool)> = lane.grid.map_or_else(Vec::new, |grid| {
				beats(grid, position - reach, position + reach)
					.into_iter()
					.map(|(time, bar)| (place(time) as f32, bar))
					.collect()
			});

			// The beat ticks first, at the lane's edges, so the loudness is drawn over them.
			for (x, _) in grid.iter().filter(|(_, bar)| !bar) {
				for y in [top, top + LANE * (1.0 - TICK)] {
					fill(
						renderer,
						Rectangle {
							x: bounds.x + x,
							y,
							width: BEAT_TICK,
							height: LANE * TICK,
						},
						palette.background.strong.color,
					);
				}
			}

			// One bar per pixel column, each the loudest step of file time it covers.
			let room = LANE / 2.0 - PADDING;
			for column in 0..bounds.width.max(0.0) as usize {
				let from = position + (column as f64 - centre as f64) / per_second * rate;
				let to = from + rate / per_second;
				let loudness = level(lane.envelope, from, to);
				if loudness == 0 {
					continue;
				}
				let half = (contrast(loudness) * room).max(0.5);
				fill(
					renderer,
					Rectangle {
						x: bounds.x + column as f32,
						y: middle - half,
						width: 1.0,
						height: half * 2.0,
					},
					if (column as f32) < centre {
						played
					} else {
						palette.secondary.base.color
					},
				);
			}

			// The bar lines over the music, in the text's own colour at half strength: they are
			// what two lanes are lined up by, so they must read through a loud passage, where a
			// line under the loudness shows only as two stubs no different from a beat's.
			let text = palette.background.base.text;
			for (x, _) in grid.iter().filter(|(_, bar)| *bar) {
				fill(
					renderer,
					Rectangle {
						x: bounds.x + x - BAR_LINE / 2.0,
						y: top,
						width: BAR_LINE,
						height: LANE,
					},
					iced::Color { a: 0.5, ..text },
				);
			}

			// The loop, then the cue points, over the bar lines: a cue point is usually on one.
			let amber = palette.warning.base.color;
			let mark = |renderer: &mut Renderer, from: f64, to: f64, colour| {
				if let Some((x, width)) = visible(from as f32, to as f32, bounds.width) {
					fill(
						renderer,
						Rectangle {
							x: bounds.x + x,
							y: top,
							width,
							height: LANE,
						},
						colour,
					);
				}
			};
			if let Some(looping) = lane.looping {
				let from = place(looping.start.as_secs_f64());
				mark(
					renderer,
					from,
					place(looping.end().as_secs_f64()).max(from + f64::from(LOOP)),
					iced::Color {
						a: LOOP_TINT,
						..amber
					},
				);
			}
			for point in lane.points.into_iter().flatten() {
				let left = place(f64::from(point) / 1000.0) - f64::from(POINT) / 2.0;
				mark(renderer, left, left + f64::from(POINT), amber);
			}
		}

		// Last, and across both lanes: one playhead, which is what the two are compared at.
		fill(
			renderer,
			Rectangle {
				x: bounds.x + centre - PLAYHEAD / 2.0,
				y: bounds.y,
				width: PLAYHEAD,
				height: bounds.height,
			},
			palette.danger.base.color,
		);
	}
}

/// How much of a lane's half-height a loudness fills, `0..=1`: squared, which is what makes a
/// kick stand out of a loud passage. The envelope is a mean level, and in a loud passage the
/// space between kicks is not much quieter than the kicks — 0.8 against 1.0, say, which drawn
/// straight is a ragged block. Squared it is 0.64 against 1.0, and the quiet stays quiet.
fn contrast(loudness: u8) -> f32 {
	let level = f32::from(loudness) / 255.0;
	level * level
}

/// The loudest envelope step between two moments of the file, in seconds — `0` where the file
/// is not, before its start or past its end, so a track's edges show as the band going quiet.
fn level(envelope: &[u8], from: f64, to: f64) -> u8 {
	let step = RHYTHM_STEP.as_secs_f64();
	if to <= 0.0 || envelope.is_empty() || !from.is_finite() || !to.is_finite() {
		return 0;
	}
	let first = (from.max(0.0) / step) as usize;
	// At least the step `from` is in, however narrow the column: zoomed in this far, several
	// columns share one step, and each must still draw it.
	let last = ((to / step).ceil() as usize)
		.max(first + 1)
		.min(envelope.len());
	envelope
		.get(first..last)
		.map_or(0, |steps| steps.iter().copied().max().unwrap_or(0))
}

/// The part of a mark reaching from `from` to `to`, in pixels, that a lane `width` wide shows: where
/// it starts, and how wide it is. `None` once all of it is off an end. Nothing else would cut it
/// there: a quad is drawn wherever it is put, over the lane's label or past the band.
fn visible(from: f32, to: f32, width: f32) -> Option<(f32, f32)> {
	let (from, to) = (from.max(0.0), to.min(width));
	(to > from).then_some((from, to - from))
}

/// Every beat of a grid between two moments of the file, as `(time, is the first of a bar)`.
///
/// Counted from the downbeat in both directions, so the beats before it — the first bar of a
/// track often starts a beat or three in — are on the grid too, and a bar is every fourth one
/// either way. Nothing before the file's start: there is no music there to mark.
fn beats(grid: Grid, from: f64, to: f64) -> Vec<(f64, bool)> {
	let period = 60.0 / f64::from(grid.bpm);
	if !(period.is_finite() && period > 0.0) {
		return Vec::new();
	}
	let downbeat = grid.downbeat.as_secs_f64();
	let first = ((from - downbeat) / period).ceil() as i64;
	let last = ((to - downbeat) / period).floor() as i64;
	(first..=last)
		.map(|beat| (downbeat + beat as f64 * period, beat.rem_euclid(4) == 0))
		.filter(|(time, _)| *time >= 0.0)
		.collect()
}

/// Where a playhead at `at` goes so its beats fall on another track's, whose playhead is at
/// `other_at` (Q94): the place nearest `at` that is as far through its beat as the other is
/// through its own. So never more than half a beat away, and never before the file's start —
/// a beat later instead. Each track's place is in its own file's time, and a beat is a beat at
/// any rate, so the rates do not come into it.
///
/// `None` for a grid with no period to count in, which the caller takes as "do not seek".
pub fn aligned(grid: Grid, at: Duration, other: Grid, other_at: Duration) -> Option<Duration> {
	let period =
		|grid: Grid| Some(60.0 / f64::from(grid.bpm)).filter(|p| p.is_finite() && *p > 0.0);
	let beat = |grid: Grid, at: Duration, period: f64| {
		(at.as_secs_f64() - grid.downbeat.as_secs_f64()) / period
	};
	let (own, theirs) = (period(grid)?, period(other)?);

	let wanted = beat(other, other_at, theirs).rem_euclid(1.0);
	let beats = (beat(grid, at, own) - wanted).round() + wanted;
	let to = grid.downbeat.as_secs_f64() + beats * own;
	Duration::try_from_secs_f64(if to < 0.0 { to + own } else { to }).ok()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_column_shows_the_loudest_step_it_covers() {
		// Arrange: four steps of 10 ms.
		let envelope = [10, 200, 30, 40];

		// Act / Assert: a column spanning the first two takes the loud one; one inside a single
		// step — zoomed in, several columns share a step — still draws that step.
		assert_eq!(level(&envelope, 0.0, 0.02), 200);
		assert_eq!(level(&envelope, 0.021, 0.022), 30);
	}

	#[test]
	fn outside_the_file_the_band_is_quiet() {
		// Arrange / Act / Assert: before the start and past the end draw nothing, and so does a
		// player with no envelope yet — a scan still running.
		let envelope = [255, 255];
		assert_eq!(level(&envelope, -1.0, -0.5), 0, "before the start");
		assert_eq!(level(&envelope, 5.0, 6.0), 0, "past the end");
		assert_eq!(level(&[], 0.0, 1.0), 0, "nothing scanned");
		assert_eq!(level(&envelope, f64::NAN, 0.01), 0, "not a number");
	}

	#[test]
	fn a_mark_is_cut_at_the_lanes_ends_and_gone_past_them() {
		// Act / Assert: a loop inside the lane, hanging off either end, wider than the lane, and
		// off it altogether, on both sides.
		assert_eq!(visible(100.0, 300.0, 800.0), Some((100.0, 200.0)));
		assert_eq!(visible(-50.0, 300.0, 800.0), Some((0.0, 300.0)));
		assert_eq!(visible(700.0, 900.0, 800.0), Some((700.0, 100.0)));
		assert_eq!(visible(-50.0, 900.0, 800.0), Some((0.0, 800.0)));
		assert_eq!(visible(-90.0, -10.0, 800.0), None);
		assert_eq!(visible(810.0, 900.0, 800.0), None);
	}

	#[test]
	fn every_fourth_beat_from_the_downbeat_starts_a_bar_both_ways() {
		// Arrange: 120 BPM, a beat every half second, the first bar starting 1.25 s in.
		let grid = Grid {
			bpm: 120.0,
			downbeat: Duration::from_millis(1250),
		};

		// Act: from the top of the file to 3.3 s.
		let found = beats(grid, -1.0, 3.3);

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
	fn the_drawn_playhead_moves_smoothly_and_stays_on_the_heard_one() {
		// Arrange: a player at 150% with the key lock on, whose audio thread publishes its
		// playhead once per 23 ms block — 34.5 ms of file a step — drawn at 60 frames a second.
		// The two beat against each other, which is the stutter this is for.
		let (rate, step, dt) = (1.5, 0.023 * 1.5, 1.0 / 60.0);
		let heard = |t: f64| (t * rate / step).floor() * step;
		let mut shown = heard(0.0);
		let mut worst_step = 0.0_f64;
		let mut worst_gap = 0.0_f64;

		// Act: three seconds of frames, the first one left to settle.
		for frame in 1..180 {
			let t = f64::from(frame) * dt;
			let was = shown;
			shown = follow(shown, heard(t), rate, dt);
			if t > 1.0 {
				worst_step = worst_step.max((shown - was - dt * rate).abs());
				worst_gap = worst_gap.max((shown - t * rate).abs());
			}
		}

		// Assert: every frame moves within 2 ms of file of the frame before — a quarter of a
		// pixel at a thousand pixels wide — where the steps it reads are 34.5 ms. And it never
		// strays from the true playhead by more than one of those steps, which is how far the
		// published one already lags.
		assert!(
			worst_step < 0.002,
			"a frame moved {worst_step:.4} s off the rate"
		);
		assert!(worst_gap < step, "{worst_gap:.4} s from the true playhead");

		// A seek is a jump, not a glide, and so is a frame too long after the last to predict.
		assert_eq!(follow(10.0, 12.0, 1.0, dt), 12.0, "a seek");
		assert_eq!(
			follow(10.0, 10.5, 1.0, 0.5),
			10.5,
			"a frame half a second late"
		);
	}

	#[test]
	fn the_drawn_playhead_stays_in_the_loop_it_goes_round() {
		// Arrange: loops from 32 beats to a thirty-second of one, at 125 BPM, played at 150% by an
		// audio thread that publishes in steps, as above.
		let (rate, step, dt) = (1.5, 0.023 * 1.5, 1.0 / 60.0);
		let mut beats = Loop::LONGEST;
		while beats >= Loop::SHORTEST {
			let looping = Loop {
				start: Duration::from_secs(10),
				beat: Duration::from_millis(480),
				beats,
			};
			let lane = Lane {
				envelope: &[],
				position: Duration::ZERO,
				rate: 1.5,
				grid: None,
				points: CuePoints::default(),
				looping: Some(looping),
				loaded: true,
				running: true,
				clock: None,
			};
			let length = looping.length().as_secs_f64();
			let heard = |t: f64| 10.0 + ((t * rate / step).floor() * step) % length;

			// Act: two rounds of the longest, frame by frame.
			let mut shown = heard(0.0);
			let mut worst = 0.0_f64;
			for frame in 1..1_300 {
				let heard = heard(f64::from(frame) * dt);
				shown = if lane.glides() {
					follow(shown, heard, rate, dt)
				} else {
					heard
				};
				worst = worst.max(shown - (10.0 + length)).max(10.0 - shown);
			}

			// Assert: never out of it by more than a step, which is how far a reading lags.
			assert!(worst < step, "{beats} beats: {worst:.3} s out of the loop");
			beats /= 2.0;
		}
	}

	#[test]
	fn a_press_grabs_the_lane_it_lands_on_and_only_a_loaded_one() {
		// Arrange: a track in Player 1, none in Player 2.
		let lane = |loaded| Lane {
			envelope: &[],
			position: Duration::ZERO,
			rate: 1.0,
			grid: None,
			points: CuePoints::default(),
			looping: None,
			loaded,
			running: loaded,
			clock: None,
		};
		let lanes = [lane(true), lane(false)];

		// Act / Assert: the upper lane down to the middle of the gap, the lower one past it —
		// which has no track, so a press there grabs nothing.
		assert_eq!(lane_at(&lanes, 0.0), Some(DeckId::One));
		assert_eq!(lane_at(&lanes, LANE + GAP / 2.0 - 0.5), Some(DeckId::One));
		assert_eq!(lane_at(&lanes, LANE + GAP / 2.0), None);
		assert_eq!(
			lane_at(&[lane(false), lane(true)], HEIGHT - 1.0),
			Some(DeckId::Two)
		);
	}

	#[test]
	fn a_dragged_lane_follows_the_hand_at_the_scale_it_is_drawn() {
		// Arrange: a band 800 pixels wide shows four seconds either side, so 100 pixels a second
		// of output.
		let width = 800.0;

		// Act / Assert: to the left brings later music under the playhead, as on a record, and to
		// the right earlier; at 150% the same hand moves half as much file again, because the
		// lane is drawn that much tighter.
		assert!(
			(dragged(30.0, -200.0, width, 1.0) - 32.0).abs() < 1e-9,
			"left is later"
		);
		assert!(
			(dragged(30.0, 100.0, width, 1.0) - 29.0).abs() < 1e-9,
			"right is earlier"
		);
		assert!(
			(dragged(30.0, -200.0, width, 1.5) - 33.0).abs() < 1e-9,
			"at 150%"
		);

		// Never before the file's start, and a slider at its pause end drags at the slowest
		// rate the lane is drawn at rather than not at all.
		assert_eq!(dragged(0.5, 400.0, width, 1.0), 0.0, "the start");
		assert!(dragged(30.0, -200.0, width, 0.0) > 30.0, "the pause end");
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
			let to = aligned(own, at, other, other_at).expect("both grids have a tempo");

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
		let again = aligned(own, at, own, Duration::from_millis(50_300)).expect("a tempo");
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
		assert_eq!(aligned(broken, at, other, at), None);
		assert_eq!(aligned(own, at, Grid { bpm: 0.0, ..other }, at), None);
	}

	#[test]
	fn a_grid_with_no_tempo_marks_nothing() {
		// Arrange / Act / Assert: a period that is not a number must not become a loop over it.
		for bpm in [0.0, -120.0, f32::NAN] {
			let grid = Grid {
				bpm,
				downbeat: Duration::ZERO,
			};
			assert!(beats(grid, 0.0, 10.0).is_empty(), "{bpm} BPM");
		}
	}
}
