//! The waveform strip in a player's panel (PLAN §14a) — the app's first custom widget, and the
//! only one that draws (`ui/pointer.rs` is the other, and it only listens).
//!
//! Everything else under `ui/` composes widgets iced already has. This one cannot: a bar
//! per pixel column is not a `row` of four hundred elements, and the shape has to be
//! re-fitted to whatever width the panel happens to have this frame. So it implements
//! `advanced::Widget` directly, which as a *picture* was three methods — `size`, `layout`,
//! `draw` — because every other one has a default that is already right for a widget with
//! no children, no state and no events.
//!
//! `fill_quad` is the whole drawing API used here, and it is the same primitive every
//! built-in widget's background is made of: there is no second, lower rendering layer
//! being reached for.
//!
//! It is now a control as well as a picture: `update` turns a press into a seek and a drag
//! into a scrub, which cost the four methods PLAN §14 said they would — `update` for the
//! events, `mouse_interaction` so the pointer says the strip is a control before it is
//! touched, and `tag` / `state` for the one bit the gesture has to remember.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::{Element, Event, Length, Rectangle, Size, Theme, mouse};

use crate::waveform;

/// The strip's height. Fixed rather than `Fill`: the panel's other rows are single lines
/// of text, so a waveform that grew with the window would swallow the space the browser
/// below is competing for (PLAN §6).
const HEIGHT: f32 = 56.0;

/// The playhead's width in pixels. One is invisible against a dense waveform.
const PLAYHEAD: f32 = 2.0;

/// The width of a music-edge mark. One pixel, and thinner than the playhead on purpose: these
/// two are landmarks, and one of them sits at the very start of most tracks, where anything
/// thicker would read as the playhead parked there (PLAN §14c).
const EDGE: f32 = 1.0;

/// The width of a cue point's mark (Q100): a playhead's, since it is where one will be sent.
/// The rhythm band marks one the same way, and a loop with the same tint.
pub const POINT: f32 = 2.0;

/// How strongly a loop's stretch is tinted (Q101): enough to see, with the music readable under it.
pub const LOOP_TINT: f32 = 0.35;

/// The shortest bar drawn for a column that has *any* signal in it. Digital silence stays
/// flat, but a quiet passage still reads as "there is a track here", which is the
/// difference between a fade-out and a scan that has not landed yet.
const MIN_BAR: f32 = 1.0;

/// The gap kept between the loudest bar and the strip's top and bottom edges, so the
/// waveform never touches its box (PLAN Q73).
const PADDING: f32 = 1.0;

/// The scanning band's thickness. Thicker than the flat line it rides on, so it reads as
/// something happening rather than as a defect in the line.
const SWEEP_BAR: f32 = 4.0;

/// One player's waveform: the scan, how far through it the playhead is, and whether a scan
/// is still running.
///
/// Borrows the scan rather than owning it — the array lives in the `Deck` and is rebuilt
/// only when a track is loaded, so cloning it into the view every frame would be a copy of
/// a couple of thousand floats for nothing.
struct Waveform<'a, Message> {
	peaks: &'a [f32],
	/// `0.0..=1.0`, or `None` when there is nothing to measure against: an empty player,
	/// or a stream whose length the decoder could not work out (PLAN §7).
	///
	/// Doubles as the answer to "is this strip clickable?", which is not a coincidence: a
	/// strip with no total to place a playhead against has no total to seek within either.
	progress: Option<f32>,
	/// Where the music starts and stops inside the track, as fractions of it, or `None` for a
	/// track nothing has scanned for its edges yet (PLAN §14c). Drawn as two marks, which is
	/// what makes the **⇥ music** button above the strip land somewhere visible rather than
	/// somewhere the user has to take on trust.
	music: Option<(f32, f32)>,
	/// The track's cue points, and the two ends of the loop it is going round, as fractions of it
	/// (Q100, Q101).
	points: Vec<f32>,
	looping: Option<(f32, f32)>,
	/// The scanning animation's phase, `0.0..=1.0`, or `None` when no scan is running —
	/// which covers an empty player and a scan that failed as well as a finished one.
	sweep: Option<f32>,
	/// What a click means, as a fraction of the track. The widget deliberately does not
	/// know what a second is: turning the fraction into a `Duration` needs the track's
	/// length, which lives in the `Deck`.
	on_seek: Box<dyn Fn(f32) -> Message + 'a>,
}

/// What the strip remembers, and the reason it has a `Tree` state at all: whether the pointer
/// is dragging along it, and where the gesture last sent the playhead. A *click* needs no
/// memory, which is why this widget had none until scrubbing was added (PLAN §14).
#[derive(Debug, Default)]
struct State {
	scrubbing: bool,
	/// The fraction this gesture last published, so it cannot publish the same one twice.
	seeked: Option<f32>,
}

impl State {
	/// Record where the gesture is now, answering whether that is somewhere new.
	///
	/// The rule this exists for is a platform one: winit's macOS backend emits a
	/// `CursorMoved` immediately *before* every `MouseInput`, so a release always arrives as
	/// a move and then a release. Without this, every click seeked twice — once on the press
	/// and once on the release's phantom move, at the same fraction. The second seek jumped
	/// the playhead back by however long the button was held, which is audible while playing
	/// as a repeat of the tenth of a second either side of the click.
	///
	/// A gesture, not a widget, remembers it: `Stop` clears this, so clicking the same spot
	/// twice seeks twice — which is what someone asking to hear that moment again wants.
	fn moved_to(&mut self, fraction: f32) -> bool {
		self.seeked.replace(fraction) != Some(fraction)
	}
}

/// What a mouse event does to a strip, given whether the pointer is over it and whether a
/// scrub is already under way.
///
/// Pure and separate from `update` for the same reason `deck::transition` is separate from
/// the app: the rules of the gesture are three lines of `match` and every one of them is
/// wrong in a way a window would have to be opened to notice. Tested at the bottom of this
/// file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scrub {
	/// Arm the drag, and seek to where the pointer went down.
	Start,
	/// Already armed: follow the pointer, inside the strip or not.
	Follow,
	/// Disarm. Not a seek — the playhead is already where the drag left it.
	Stop,
	Ignore,
}

/// The gesture, as a function of the event and the two bits of context around it.
fn scrub(event: &Event, over: bool, scrubbing: bool) -> Scrub {
	match event {
		// A press *inside* the strip only. Elsewhere in the window it belongs to something
		// else, and arming on it would make the next mouse move seek out of nowhere.
		Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => Scrub::Start,
		// A move is followed wherever it goes once armed — over the panel above, past either
		// end of the strip, outside the window. `seek_fraction` clamps, so leaving the strip
		// parks the playhead at the edge it left by, which is what makes a scrub forgiving of
		// a hand that wanders.
		Event::Mouse(mouse::Event::CursorMoved { .. }) if scrubbing => Scrub::Follow,
		// A release disarms wherever it happens, `over` or not: a button let go outside the
		// strip is still let go, and a strip left armed would scrub on the next stray move.
		Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Scrub::Stop,
		_ => Scrub::Ignore,
	}
}

/// The strip, ready to drop into a panel.
///
/// A function rather than a public struct, because there is nothing to configure: every
/// choice it could offer is a constant above, decided once for both players.
pub fn view<'a, Message: 'a>(
	peaks: &'a [f32],
	progress: Option<f32>,
	music: Option<(f32, f32)>,
	points: Vec<f32>,
	looping: Option<(f32, f32)>,
	sweep: Option<f32>,
	on_seek: impl Fn(f32) -> Message + 'a,
) -> Element<'a, Message> {
	Element::new(Waveform {
		peaks,
		progress,
		music,
		points,
		looping,
		sweep,
		on_seek: Box::new(on_seek),
	})
}

/// Implemented for the concrete `Theme` rather than a generic one, because the colours are
/// read from its palette. Naming roles instead of colours is what keeps the strip legible
/// when the theme changes (Q109) — but a *role* is not automatically a contrast, and
/// the first attempt at this widget proved it by drawing nothing anyone could see: the bed
/// was `background.weak`, which is exactly what `container::rounded_box` paints the panel
/// behind it, and the bars were `background.strong`, thirteen levels of grey above that in
/// a bar one pixel wide. The four roles below were picked by printing the palette and
/// comparing, which is the only way to know:
///
/// | part | role | value |
/// |---|---|---|
/// | the bed | `background.weakest` | `#252525`, darker than the panel's `#373737` |
/// | not yet played | `secondary.base` | `#8d8d8d` |
/// | already played | `primary.base` | the player's own color (Q104) |
/// | the playhead | `danger.base` | `#f24822` |
impl<Message, Renderer> Widget<Message, Theme, Renderer> for Waveform<'_, Message>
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

	/// A left press inside the strip is a seek, and holding it is a scrub (PLAN §14).
	///
	/// Press, not release: a transport control should answer the instant the button goes
	/// down, and waiting for the release would make a click that drifted a few pixels feel
	/// like it went somewhere else. A scrub is then the same seek repeated, which is why
	/// adding it needed no new message and no new arm in the app — the widget publishes the
	/// fraction it always published, just more often.
	///
	/// `ponytail:` one seek per pointer move, and `Engine::seek` blocks the GUI thread until
	/// the audio thread has done it. Fine for a local file, where the seek is a format-level
	/// jump rather than a decode; if a slow source ever makes a scrub stutter, the fix is to
	/// coalesce the moves within a frame rather than to make the widget cleverer.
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
		let bounds = layout.bounds();
		let state = tree.state.downcast_mut::<State>();

		// The strip's guard rather than the gesture's, so it is checked before the state
		// machine and an empty player can never arm one: a strip with no length has nothing
		// for a fraction to be a fraction of. Disarming rather than merely returning covers
		// the track being unloaded mid-drag.
		if self.progress.is_none() {
			*state = State::default();
			return;
		}

		match scrub(event, cursor.is_over(bounds), state.scrubbing) {
			Scrub::Start => state.scrubbing = true,
			Scrub::Follow => {}
			Scrub::Stop => {
				*state = State::default();
				return;
			}
			Scrub::Ignore => return,
		}

		// The event's own position for a move, because that is the one the move is *about*;
		// the cursor for the press, which is over the strip by the time `Start` is returned.
		let position = match event {
			Event::Mouse(mouse::Event::CursorMoved { position }) => Some(*position),
			_ => cursor.position(),
		};
		let Some(position) = position else {
			return;
		};

		if let Some(fraction) = seek_fraction(bounds.width, position.x - bounds.x) {
			// Only when it is somewhere the gesture has not already been: a seek to where the
			// playhead was already sent is not a no-op, it is a jump backwards to it.
			if state.moved_to(fraction) {
				shell.publish((self.on_seek)(fraction));
			}
			// Nothing under this strip handles a left press today — the panel's `mouse_area`
			// exists only while a drag is armed and only watches enter/exit. This is the
			// contract every built-in control keeps anyway: a widget that acted on a click
			// says so, rather than letting it fall through and be acted on twice.
			shell.capture_event();
		}
	}

	/// A pointer over a strip that can be seeked, and nothing over one that cannot — so an
	/// empty player is visibly not a control, without needing a disabled look.
	///
	/// It stays a pointer for as long as a scrub is held, wherever the cursor has wandered
	/// to: the gesture still belongs to this strip, and a cursor that changed shape halfway
	/// through would say it had been dropped.
	fn mouse_interaction(
		&self,
		tree: &Tree,
		layout: Layout<'_>,
		cursor: mouse::Cursor,
		_viewport: &Rectangle,
		_renderer: &Renderer,
	) -> mouse::Interaction {
		let scrubbing = tree.state.downcast_ref::<State>().scrubbing;

		if self.progress.is_some() && (scrubbing || cursor.is_over(layout.bounds())) {
			mouse::Interaction::Pointer
		} else {
			mouse::Interaction::None
		}
	}

	/// `atomic`, because this widget has no children and no intrinsic size to negotiate:
	/// it takes the width it is given and the height it asked for.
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
		_tree: &Tree,
		renderer: &mut Renderer,
		theme: &Theme,
		_style: &renderer::Style,
		layout: Layout<'_>,
		_cursor: mouse::Cursor,
		_viewport: &Rectangle,
	) {
		let bounds = layout.bounds();
		let palette = theme.extended_palette();

		// The bed, drawn first and always: an empty player, or one whose scan is still
		// running, has to read as a control rather than as a gap in the panel. Which means
		// it has to be *darker* than the panel, not merely a different name for it.
		renderer.fill_quad(
			renderer::Quad {
				bounds,
				border: iced::border::rounded(2.0),
				..Default::default()
			},
			palette.background.weakest.color,
		);

		// One bar per pixel of the width actually laid out — which is why the scan's own
		// length is not the loop bound (PLAN §14a).
		let columns = bounds.width.max(0.0) as usize;
		let middle = bounds.y + bounds.height / 2.0;
		let played = self.progress.unwrap_or(0.0) * bounds.width;

		// A flat line while there is no scan: an empty player, or the moment before a track's
		// shape arrives. Without it the strip is a bare rectangle, which reads as broken
		// rather than as waiting — which is exactly how the first version of this widget was
		// reported, when a contrast mistake made every bar invisible.
		if self.peaks.is_empty() {
			renderer.fill_quad(
				renderer::Quad {
					bounds: Rectangle {
						x: bounds.x,
						y: middle - MIN_BAR / 2.0,
						width: bounds.width,
						height: MIN_BAR,
					},
					..Default::default()
				},
				palette.secondary.base.color,
			);

			// A band travelling along that line while the decode runs. It says "working"
			// rather than "empty", and it is drawn here rather than written in the status
			// bar because this is the thing being waited for (PLAN §14a).
			if let Some((start, end)) = self.sweep.and_then(|phase| sweep_band(bounds.width, phase))
			{
				renderer.fill_quad(
					renderer::Quad {
						bounds: Rectangle {
							x: bounds.x + start,
							y: middle - SWEEP_BAR / 2.0,
							width: end - start,
							height: SWEEP_BAR,
						},
						border: iced::border::rounded(SWEEP_BAR / 2.0),
						..Default::default()
					},
					palette.primary.base.color,
				);
			}
		}

		for column in 0..columns {
			let peak = waveform::column_peak(self.peaks, column, columns);
			// Silence is drawn as nothing at all, not as a hairline: a gap between tracks
			// should look like a gap.
			if peak <= 0.0 {
				continue;
			}

			// Mirrored about the middle, because a waveform is an envelope and not a bar
			// chart growing off the floor.
			let half = bar_half(peak, bounds.height);
			let colour = if (column as f32) < played {
				palette.primary.base.color
			} else {
				palette.secondary.base.color
			};

			renderer.fill_quad(
				renderer::Quad {
					bounds: Rectangle {
						x: bounds.x + column as f32,
						y: middle - half,
						width: 1.0,
						height: half * 2.0,
					},
					..Default::default()
				},
				colour,
			);
		}

		// The music's two edges, under the playhead and over the bars: a full-height hairline
		// at each, in the same green the drop ring and the drag caret use, because it answers
		// the same kind of question — this is the place a control is talking about (PLAN §14c).
		if let Some((start, end)) = self.music {
			for edge in [start, end] {
				renderer.fill_quad(
					renderer::Quad {
						bounds: Rectangle {
							x: bounds.x + (edge * bounds.width).clamp(0.0, bounds.width - EDGE),
							y: bounds.y,
							width: EDGE,
							height: bounds.height,
						},
						..Default::default()
					},
					palette.success.base.color,
				);
			}
		}

		// The loop as a tint over its stretch of the track, and the cue points as lines over that,
		// both in amber: the one role in the palette nothing else on the strip uses.
		let amber = palette.warning.base.color;
		if let Some((start, end)) = self.looping {
			renderer.fill_quad(
				renderer::Quad {
					bounds: Rectangle {
						x: bounds.x + start * bounds.width,
						y: bounds.y,
						// A bar of a long track is a pixel or two, and still has to be seen.
						width: ((end - start) * bounds.width).max(POINT),
						height: bounds.height,
					},
					..Default::default()
				},
				iced::Color {
					a: LOOP_TINT,
					..amber
				},
			);
		}
		for point in &self.points {
			renderer.fill_quad(
				renderer::Quad {
					bounds: Rectangle {
						x: bounds.x + (point * bounds.width).clamp(0.0, bounds.width - POINT),
						y: bounds.y,
						width: POINT,
						height: bounds.height,
					},
					..Default::default()
				},
				amber,
			);
		}

		// Last, so it is never buried under a loud bar — and only when there is a length to
		// place it against, since a position with no total means no position on screen.
		if self.progress.is_some() {
			renderer.fill_quad(
				renderer::Quad {
					bounds: Rectangle {
						// Clamped so the head stays inside the strip at the very end of a
						// track rather than hanging over the panel's edge.
						x: bounds.x + played.clamp(0.0, (bounds.width - PLAYHEAD).max(0.0)),
						y: bounds.y,
						width: PLAYHEAD,
						height: bounds.height,
					},
					..Default::default()
				},
				palette.danger.base.color,
			);
		}
	}
}

/// The gesture's rules, which are the only thing in this file a test can reach: everything
/// else here is a `fill_quad` (PLAN §14).
/// The strip's own geometry, which is about pixels rather than about a file (Q46).
///
/// These two moved here from `waveform.rs` because that module is about what is *in* a file —
/// how loud it is, where the music starts, how fast it beats — and neither of these has ever
/// asked it anything. They take a width and give back a place on it. They kept their tests,
/// which is the whole reason they were ever written as functions at all.
/// How much of the strip the scanning band covers, as a fraction of its width.
const SWEEP_WIDTH: f32 = 0.18;

/// The visible part of the scanning band, as `(start, end)` offsets into a strip `width`
/// wide, or `None` when the band is entirely off one end.
///
/// `phase` runs `0.0..=1.0` and the band travels from *fully off the left* to *fully off
/// the right*, so it slides in and out rather than appearing and vanishing at the edges.
/// That is the whole reason this is arithmetic worth its own function: the clamping at both
/// ends is where an off-by-one would draw a band hanging outside the strip, and the caller
/// is a `draw`.
pub fn sweep_band(width: f32, phase: f32) -> Option<(f32, f32)> {
	if width <= 0.0 {
		return None;
	}

	let band = width * SWEEP_WIDTH;
	let left = phase.clamp(0.0, 1.0) * (width + band) - band;

	let start = left.max(0.0);
	let end = (left + band).min(width);

	(end > start).then_some((start, end))
}

/// How far a column's bar reaches above and below the strip's middle (PLAN Q73).
///
/// Full scale reaches the edge less `PADDING`, and a peak past it, which a lossy decode keeps,
/// stops there too: the strip shows the shape, and the limiter on the mix is what deals with
/// the level. The last `min` is for a strip too short for its padding, where even `MIN_BAR`
/// would not fit.
fn bar_half(peak: f32, height: f32) -> f32 {
	let room = (height / 2.0 - PADDING).max(0.0);
	(peak.min(1.0) * room).max(MIN_BAR / 2.0).min(room)
}

/// Where a click `x` pixels into a strip `width` wide lands in the track, as a fraction of
/// its length. `None` for a strip with no width.
///
/// The `None` is not politeness about a degenerate case. The caller multiplies a `Duration`
/// by this, and `Duration::mul_f32` **panics** on a `NaN` rather than saturating — so a
/// mis-measured strip would take the app down mid-click.
///
/// Guarding the width alone is not enough, which the test below found rather than the
/// author: `f32::clamp` passes a `NaN` **straight through**, so `clamp(0.0, 1.0)` is not a
/// range guarantee at all. The range test on the way out is the actual guard; the clamp
/// only handles a pointer dragged past either edge.
pub fn seek_fraction(width: f32, x: f32) -> Option<f32> {
	if width <= 0.0 {
		return None;
	}

	let fraction = (x / width).clamp(0.0, 1.0);
	(0.0..=1.0).contains(&fraction).then_some(fraction)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// A bar stays inside its strip with a pixel to spare at each edge, however loud its
	/// column: a lossy decode keeps what is past full scale now (PLAN Q73), and a peak of 1.2
	/// once drew a bar a fifth taller than the strip, over the controls around it.
	#[test]
	fn a_bar_never_touches_the_edges_of_its_strip() {
		// Arrange: the strip's own height, so a pixel's room is 27 either way.
		let room = HEIGHT / 2.0 - 1.0;

		// Act / Assert: full scale and past it reach the room and no further; below it, in
		// proportion; and a strip with no room draws nothing rather than a negative bar.
		for peak in [1.0, 1.2, 1.5] {
			assert_eq!(bar_half(peak, HEIGHT), room, "a peak of {peak}");
		}
		assert_eq!(bar_half(0.5, HEIGHT), room / 2.0);
		assert_eq!(
			bar_half(0.001, HEIGHT),
			MIN_BAR / 2.0,
			"a quiet column still shows"
		);
		assert_eq!(bar_half(1.0, 1.0), 0.0, "a strip too short for its padding");
	}

	fn pressed() -> Event {
		Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
	}

	fn released() -> Event {
		Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
	}

	fn moved() -> Event {
		Event::Mouse(mouse::Event::CursorMoved {
			position: iced::Point::new(10.0, 10.0),
		})
	}

	#[test]
	fn a_press_arms_a_scrub_only_over_the_strip() {
		// Arrange / Act / Assert: a press elsewhere in the window must leave the strip
		// disarmed, or the next mouse move anywhere would seek a track nobody touched.
		assert_eq!(scrub(&pressed(), true, false), Scrub::Start, "over");
		assert_eq!(scrub(&pressed(), false, false), Scrub::Ignore, "elsewhere");
	}

	#[test]
	fn a_move_seeks_only_while_the_button_is_held() {
		// Arrange / Act / Assert: the whole difference between a scrub and a hover. Note
		// the second case — armed and *outside* the strip still follows, which is what lets
		// a drag run past either end.
		assert_eq!(scrub(&moved(), true, true), Scrub::Follow, "held, over");
		assert_eq!(scrub(&moved(), false, true), Scrub::Follow, "held, outside");
		assert_eq!(
			scrub(&moved(), true, false),
			Scrub::Ignore,
			"merely hovering"
		);
	}

	#[test]
	fn a_release_disarms_wherever_it_happens() {
		// Arrange / Act / Assert: a scrub that ended over the mixer, the browser or off the
		// window is still ended. A strip left armed would scrub on the next stray move.
		for over in [true, false] {
			assert_eq!(scrub(&released(), over, true), Scrub::Stop, "over: {over}");
		}
	}

	/// The regression: teleporting while playing replayed a tenth of a second from the click
	/// target, because a click seeked twice.
	///
	/// winit's macOS backend calls `mouse_motion` before `mouse_click` on both the down and
	/// the up, so a press-and-release reaches this widget as *four* events. Replayed here in
	/// that order, because the bug is entirely in the order — every one of these events is
	/// handled correctly on its own.
	#[test]
	fn one_click_is_one_seek() {
		// Arrange: the four events macOS really sends for a single click, and the fraction
		// the pointer is over for all of them.
		let click = [moved(), pressed(), moved(), released()];
		let fraction = 0.25;
		let mut state = State::default();
		let mut seeks = 0;

		// Act: the same walk `update` does, minus the layout it needs a window for.
		for event in &click {
			match scrub(event, true, state.scrubbing) {
				Scrub::Start => state.scrubbing = true,
				Scrub::Follow => {}
				Scrub::Stop => {
					state = State::default();
					continue;
				}
				Scrub::Ignore => continue,
			}
			if state.moved_to(fraction) {
				seeks += 1;
			}
		}

		// Assert: one. Two is the bug — the second lands on the target the press already
		// reached, so the player jumps back by however long the button was held.
		assert_eq!(seeks, 1);
		assert!(!state.scrubbing, "the release still disarms");
	}

	#[test]
	fn a_scrub_seeks_once_per_place_it_reaches() {
		// Arrange: a drag that pauses — a hand held still still produces moves, and macOS
		// adds one more before the release.
		let mut state = State {
			scrubbing: true,
			..Default::default()
		};

		// Act / Assert: a fraction that has not changed is not a seek, and the same fraction
		// arriving again after a real move is, because the playhead has left it since.
		assert!(state.moved_to(0.4), "the first place it reaches");
		assert!(!state.moved_to(0.4), "held still");
		assert!(state.moved_to(0.7), "dragged on");
		assert!(state.moved_to(0.4), "dragged back");

		// And a fresh gesture starts with no memory, so clicking the same spot twice replays
		// it twice — which is the point of clicking it again.
		let mut next = State::default();
		assert!(next.moved_to(0.4));
	}

	#[test]
	fn nothing_else_touches_the_playhead() {
		// Arrange: the events that pass through this widget in quantity and must cost it
		// nothing — the right button, and the wheel over a strip.
		let others = [
			Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),
			Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right)),
			Event::Mouse(mouse::Event::CursorLeft),
		];

		// Act / Assert: including while armed, since a right-click mid-scrub must not end it.
		for event in others {
			assert_eq!(scrub(&event, true, true), Scrub::Ignore, "{event:?}");
		}
	}

	#[test]
	fn the_scanning_band_slides_in_and_out_rather_than_appearing() {
		// Arrange / Act / Assert: off both ends at the extremes, and fully inside halfway.
		assert_eq!(sweep_band(100.0, 0.0), None, "still off the left");
		assert_eq!(sweep_band(100.0, 1.0), None, "already off the right");

		let (start, end) = sweep_band(100.0, 0.5).expect("visible halfway");
		assert!(
			start > 0.0 && end < 100.0,
			"{start}..{end} should be inside"
		);
		assert!((end - start - 18.0).abs() < 0.01, "full width halfway");
	}

	#[test]
	fn the_scanning_band_never_leaves_the_strip() {
		// Arrange / Act / Assert: the guard, for the same reason as the columns above —
		// this is read by a `draw`, including on a strip of no width at all.
		assert_eq!(sweep_band(0.0, 0.5), None, "a strip with no width");

		for step in 0..=100 {
			let phase = step as f32 / 100.0;
			if let Some((start, end)) = sweep_band(240.0, phase) {
				assert!(
					start >= 0.0 && end <= 240.0 && start < end,
					"phase {phase} gave {start}..{end}"
				);
			}
		}
	}

	#[test]
	fn a_click_maps_to_the_fraction_of_the_track_under_it() {
		// Arrange / Act / Assert: both ends exact, because clicking the very start of a
		// strip has to mean 0 and not "nearly 0".
		assert_eq!(seek_fraction(400.0, 0.0), Some(0.0));
		assert_eq!(seek_fraction(400.0, 400.0), Some(1.0));
		assert_eq!(seek_fraction(400.0, 100.0), Some(0.25));
	}

	#[test]
	fn a_click_can_never_produce_a_fraction_that_panics_a_duration() {
		// Arrange / Act / Assert: `Duration::mul_f32` panics on a `NaN` or a negative, so
		// this is the guard that keeps a mis-measured strip from taking the app down.
		assert_eq!(seek_fraction(0.0, 10.0), None, "a strip with no width");
		assert_eq!(seek_fraction(-5.0, 10.0), None, "a negative width");

		// A pointer past either edge — reachable while a button is held and dragged.
		assert_eq!(seek_fraction(400.0, -30.0), Some(0.0), "left of the strip");
		assert_eq!(seek_fraction(400.0, 900.0), Some(1.0), "right of the strip");

		for (width, x) in [(400.0, f32::NAN), (f32::NAN, 10.0), (400.0, f32::INFINITY)] {
			let fraction = seek_fraction(width, x);
			assert!(
				fraction.is_none_or(|f| (0.0..=1.0).contains(&f)),
				"width {width}, x {x} gave {fraction:?}"
			);
		}
	}
}
