//! One player's panel (PLAN §6, §7): what is loaded, where the playhead is, and the
//! three transport buttons.

use std::time::Duration;

use iced::widget::{Space, button, checkbox, column, container, mouse_area, row, slider, text};
use iced::{Center, Element, Fill, Right, Theme, mouse};

use crate::app::Message;
use crate::deck::{self, Deck, DeckId, Loop, Transport};
use crate::settings::CuePoints;
use crate::ui;
use crate::waveform::{Key, Trim};

/// The rate readout's width, pinned so the slider beside it does not resize as the numbers
/// change under it. Wide enough for the longest thing it can say — `200% · 199.9 · A#m`.
const READOUT_WIDTH: f32 = 132.0;

/// How much of a track name fits before it is elided. Fixed rather than measured: a
/// responsive elide needs the widget's real width, which only `advanced` gives (PLAN §3).
const TITLE_CHARS: usize = 34;

/// How far a held nudge bends the rate (Q94). At 4% a 20 ms slip is gone in half a second of
/// holding — slow enough to let go on the beat — and with the key lock off the pitch moves
/// about two thirds of a semitone, which reads as a nudge rather than a key change.
const NUDGE: f32 = 0.04;

/// The drop ring's thickness. Thick enough to read as an answer to "where is this going?"
/// from across the window, which is the whole job it has.
const RING_WIDTH: f32 = 2.0;

/// `ring` lights this player as the one a release would land on — under the cursor for an
/// in-app drag, derived for an OS drop, and never on both (PLAN §10). `sweep` is the
/// scanning animation's phase, which the strip uses only while this player is being
/// scanned (PLAN §14a). `trim` is where the music inside the loaded track sits, if anything
/// has worked it out — the two jump buttons and the strip's two marks (PLAN §14c). `tempo`
/// is the loaded track's, corrections applied, and `key` the loaded track's, both for the rate
/// slider's readout (PLAN §7c, §14e). `sync` is whether there is a rate that would match the
/// other player's tempo (Q93). `points` is the loaded track's cue points (Q100).
#[expect(
	clippy::too_many_arguments,
	reason = "each is a separate lookup the app makes for this one panel"
)]
pub fn view(
	id: DeckId,
	deck: &Deck,
	trim: Option<Trim>,
	tempo: Option<f32>,
	key: Option<Key>,
	sync: bool,
	points: CuePoints,
	ring: bool,
	sweep: f32,
) -> Element<'_, Message> {
	let loaded = deck.transport.has_track();
	// Asked once and used three times below. The decoder cannot always answer it (PLAN §7),
	// and every one of the three has a different thing to do about that.
	let length = deck.track.as_ref().and_then(|track| track.duration);

	// Disabled rather than hidden: buttons that come and go make the panel jump, and the
	// user learns the layout from the empty state.
	let transport_button = |label: &'static str, event: deck::Event, enabled: bool| {
		button(text(label).size(18))
			.padding([4, 9])
			.on_press_maybe(enabled.then_some(Message::Transport(id, event)))
	};

	let panel = container(
		column![
			row![
				// As tall as the two lines beside it.
				text(id.number()).size(34).style(text::primary),
				column![
					text(state_label(deck.transport)).size(13),
					text(ui::elide_middle(deck.title(), TITLE_CHARS)).size(16),
				]
				.spacing(8),
			]
			.spacing(10)
			.align_y(Center),
			row![
				text(ui::format_transport(deck.position, length))
					.size(13)
					.width(Fill),
				row(points
					.into_iter()
					.enumerate()
					.map(|(pad, at)| point(id, pad, at, loaded)))
				.spacing(2),
				jump("⇤ 0:00", loaded.then_some(Duration::ZERO), id),
				jump(
					"⇥ music",
					trim.map(|trim| trim.start).filter(|_| loaded),
					id
				),
			]
			.spacing(6)
			.align_y(Center),
			ui::waveform::view(
				&deck.peaks,
				progress(deck.position, length),
				music_span(length, trim),
				points
					.iter()
					.flatten()
					.filter_map(|at| progress(Duration::from_millis(u64::from(*at)), length))
					.collect(),
				deck.looping.and_then(|looping| {
					progress(looping.start, length).zip(progress(looping.end(), length))
				}),
				deck.scanning.then_some(sweep),
				move |fraction| Message::Seeked(id, fraction),
			),
			// The rate slider (PLAN §7c): 0% is a pause, 100% the track's own speed, 200%
			// double. Live even with nothing loaded, like the mixer's faders — it is a
			// setting, and the next track picks it up. **MT/KL** is what the slider means:
			// off it is varispeed and the pitch moves, on it is tempo alone.
			row![
				checkbox(deck.key_lock)
					.label("MT/KL")
					.text_size(11)
					.size(14)
					.on_toggle(move |on| Message::KeyLockToggled(id, on)),
				slider(0.0..=2.0, deck.rate, move |rate| Message::RateChanged(
					id, rate
				))
				.step(0.01_f32),
				// The value a mouse cannot land on by luck, same as the crossfader's centre.
				button(text("100%").size(11))
					.padding([2, 6])
					.style(button::text)
					.on_press(Message::RateChanged(id, 1.0)),
				// The other player's tempo, and its beats while both play (Q93, Q94).
				button(text("Sync.").size(11))
					.padding([2, 6])
					.style(button::text)
					.on_press_maybe(sync.then_some(Message::Synced(id))),
				nudge("«", 1.0 - NUDGE, id, deck.is_playing()),
				nudge("»", 1.0 + NUDGE, id, deck.is_playing()),
				text(rate_label(deck.rate, tempo, key, deck.key_lock))
					.size(11)
					.width(READOUT_WIDTH)
					.align_x(Right),
			]
			.spacing(6)
			.align_y(Center),
			row![
				transport_button("▶", deck::Event::Play, loaded && !deck.is_playing()),
				transport_button("⏸", deck::Event::Pause, deck.is_playing()),
				transport_button("⏹", deck::Event::Stop, loaded),
				button(text("Load…").size(13))
					.padding([6, 6])
					.on_press(Message::LoadPressed(id)),
				// Dead when there is nothing to take out, like every control in this panel.
				button(text("Unload").size(13))
					.padding([6, 6])
					.on_press_maybe(loaded.then_some(Message::UnloadPressed(id))),
				Space::new().width(Fill),
				loop_buttons(id, deck, loaded && tempo.is_some()),
			]
			.spacing(6)
			.align_y(Center),
		]
		.spacing(8),
	)
	.style(move |theme: &Theme| panel_style(theme, ring))
	.padding(12)
	// The height is left to shrink, not `Fill`: every row above is a fixed size, so filling
	// would only pad the panel with empty space — and the queue below it is what should take
	// the room a divider drag adds (PLAN §7a).
	.width(Fill);
	ui::of_player(id, panel)
}

/// The panel, plus the drop ring when this is the player a release would land on.
///
/// Green from the `success` palette rather than a hand-picked colour, so it stays legible
/// if the theme ever changes, and distinct from the focus ring, which is `primary`.
fn panel_style(theme: &Theme, ring: bool) -> container::Style {
	let base = container::rounded_box(theme);
	if !ring {
		return base;
	}

	container::Style {
		border: base
			.border
			.color(theme.extended_palette().success.strong.color)
			.width(RING_WIDTH),
		..base
	}
}

/// One of the two places above the strip a playhead can be sent (PLAN §14c).
///
/// Dead when there is nowhere to go: no track at all, or a track nothing has found the music
/// in yet. Dead rather than absent, like every other control in this panel — a button that
/// came and went as scans landed would make the row jump under the pointer.
fn jump(label: &'static str, to: Option<Duration>, id: DeckId) -> Element<'static, Message> {
	button(text(label).size(11))
		.padding([2, 6])
		.on_press_maybe(to.map(|to| Message::Jumped(id, to)))
		.into()
}

/// One of a track's four cue points (Q100): pressed, an empty one takes the place the track is at
/// and a set one sends the playhead there. A right press empties it.
fn point(id: DeckId, pad: usize, at: Option<u32>, loaded: bool) -> Element<'static, Message> {
	let face = button(text(pad + 1).size(11))
		.padding([2, 7])
		.style(if at.is_some() {
			button::warning
		} else {
			button::secondary
		})
		.on_press_maybe(loaded.then_some(Message::CuePointPressed(id, pad)));
	if at.is_none() {
		return face.into();
	}
	mouse_area(face)
		.on_right_press(Message::CuePointCleared(id, pad))
		.into()
}

/// The loop's switch, between the two buttons that move it by a beat (Q102), and the two that halve
/// and double it (Q101). Dead on a track with no tempo, which has no beats to count one in — but
/// never while going round, or there would be no way out. There is nothing to move until then.
fn loop_buttons(id: DeckId, deck: &Deck, countable: bool) -> Element<'static, Message> {
	let beats = deck.loop_beats;
	let live = countable || deck.looping.is_some();
	let sized = |label: &'static str, beats: f64| {
		button(text(label).size(11))
			.padding([2, 6])
			.style(button::text)
			.on_press_maybe(
				(live && (Loop::SHORTEST..=Loop::LONGEST).contains(&beats))
					.then_some(Message::LoopSized(id, beats)),
			)
	};
	let moved = |label: &'static str, later: bool| {
		let to = deck.looping.and_then(|looping| looping.moved(later));
		button(text(label).size(11))
			.padding([2, 5])
			.style(button::text)
			.on_press_maybe(to.map(|_| Message::LoopMoved(id, later)))
	};
	row![
		moved("◄", false),
		button(text(format!("Loop {}", Loop::size(beats))).size(13))
			.padding([6, 6])
			.style(if deck.looping.is_some() {
				button::warning
			} else {
				button::secondary
			})
			.on_press_maybe(live.then_some(Message::LoopPressed(id))),
		moved("►", true),
		sized("/2", beats / 2.0),
		sized("×2", beats * 2.0),
	]
	.align_y(Center)
	.into()
}

/// One of the two nudges (Q94): held, the player runs `bend` times faster, and the release —
/// caught anywhere by the app, not here — gives the slider's rate back.
///
/// A `mouse_area` round a styled text rather than a `button`: a button reports a click on its
/// *release* and swallows the press, and a nudge is the time between the two. Dead while the
/// player is not playing, where there are no beats to move.
fn nudge(label: &'static str, bend: f32, id: DeckId, live: bool) -> Element<'static, Message> {
	let face = container(text(label).size(13))
		.padding([0, 6])
		.style(move |theme: &Theme| {
			let palette = theme.extended_palette();
			container::Style {
				text_color: Some(if live {
					palette.background.base.text
				} else {
					palette.background.strong.color
				}),
				..container::Style::default()
			}
		});
	if !live {
		return face.into();
	}
	mouse_area(face)
		.on_press(Message::Nudged(id, bend))
		.interaction(mouse::Interaction::Pointer)
		.into()
}

/// What the rate slider reads as: the percentage, the tempo it produces, and the key that is
/// coming out (PLAN §7c, §14e).
///
/// The effective tempo is the track's own times the rate — the one multiplication the whole
/// slider is for — to one decimal, because two would claim a precision the detector does not
/// have once it is scaled. Each part is dropped rather than guessed at when the scan has not
/// landed: a readout that guessed would be a readout that lies for the first few seconds.
fn rate_label(rate: f32, tempo: Option<f32>, key: Option<Key>, locked: bool) -> String {
	let mut label = format!("{:.0}%", rate * 100.0);
	if let Some(tempo) = tempo {
		label.push_str(&format!(" · {:.1}", tempo * rate));
	}
	if let Some(key) = heard_key(key, rate, locked) {
		label.push_str(&format!(" · {}", key.label()));
	}
	label
}

/// The rate that makes this player's tempo the other's (Q93): the other's tempo as it comes out,
/// divided by this track's own.
///
/// `None` when it cannot be done honestly: a tempo not known on either side, or a rate the slider
/// does not have — past 200%, or under the floor, where it would pause this player instead.
pub fn sync_rate(own: Option<f32>, other: Option<f32>, other_rate: f32) -> Option<f32> {
	let rate = other? * other_rate / own?;
	(deck::RATE_FLOOR..=2.0).contains(&rate).then_some(rate)
}

/// The key the player is actually putting out: the track's own under the lock, and the track's
/// own *transposed* without it, because varispeed moves the pitch (PLAN §7c).
///
/// Twelve semitones to the doubling, so the shift is `12 × log2(rate)` — 150% is a fifth up,
/// which is the whole reason MT/KL exists. Rounded to the nearest semitone, which is the only
/// thing a key name can say: a 3% nudge really is 51 cents sharp, and this will call that a
/// semitone rather than invent a notation for it. At 0% nothing is heard at all, so the
/// track's own key is what the readout keeps showing.
fn heard_key(key: Option<Key>, rate: f32, locked: bool) -> Option<Key> {
	let key = key?;
	if locked || rate <= 0.0 {
		return Some(key);
	}

	let semitones = (rate.log2() * 12.0).round() as i32;
	Some(Key {
		root: (i32::from(key.root) + semitones).rem_euclid(12) as u8,
		minor: key.minor,
	})
}

/// The music's two edges as fractions of the track, for the marks on the strip.
///
/// `None` unless everything needed is there — a length to divide by and a trim — because a
/// mark drawn against a length the app had to guess at would be a line in the wrong place,
/// which is worse than no line.
///
/// Takes the length rather than the `Deck` it came from, so the arithmetic can be checked
/// without one: this is a divide and two clamps, and every one of its interesting cases is a
/// number no player can be put into on purpose (PLAN §12).
fn music_span(length: Option<Duration>, trim: Option<Trim>) -> Option<(f32, f32)> {
	let total = length?.as_secs_f32();
	let trim = trim?;

	// The same positive test `progress` uses rather than a `<= 0.0` guard, and for the reason
	// `seek_fraction` learned the hard way (PLAN §14b): `f32::clamp` passes a `NaN` straight
	// through, so a guard that only refuses zero would draw two marks at nowhere.
	(total > 0.0).then(|| {
		(
			(trim.start.as_secs_f32() / total).clamp(0.0, 1.0),
			(trim.end.as_secs_f32() / total).clamp(0.0, 1.0),
		)
	})
}

/// How far through the track the playhead is, for the waveform's playhead line.
///
/// `None` whenever there is nothing to measure against — an empty player, or a stream the
/// decoder could not give a length for (PLAN §7) — which is the case the readout above
/// shows as `--:--` and the strip shows by drawing no playhead at all.
fn progress(position: Duration, length: Option<Duration>) -> Option<f32> {
	let total = length?.as_secs_f32();
	// A zero-length track would divide by nothing, and a playhead can overrun its total by
	// a tick's worth at the very end, so the ratio is clamped rather than trusted.
	(total > 0.0).then(|| (position.as_secs_f32() / total).clamp(0.0, 1.0))
}

/// The transport state, in the user's words rather than the enum's.
fn state_label(transport: Transport) -> &'static str {
	match transport {
		Transport::Empty => "",
		Transport::Stopped => "stopped",
		Transport::Playing => "playing",
		Transport::Paused => "paused",
	}
}

/// The two divisions in this panel. Everything else here builds widgets (PLAN §12).
#[cfg(test)]
mod tests {
	use super::*;

	/// Seconds as a `Duration`, since every case below is written in them.
	fn secs(seconds: f32) -> Duration {
		Duration::from_secs_f32(seconds)
	}

	/// C major and A minor, the two roots every case below is written from.
	const C: Option<Key> = Some(Key {
		root: 0,
		minor: false,
	});
	const A_MINOR: Option<Key> = Some(Key {
		root: 9,
		minor: true,
	});

	#[test]
	fn the_rate_readout_multiplies_only_a_tempo_it_actually_has() {
		// Arrange / Act / Assert: the percentage always; the effective tempo only once the
		// scan has said what the track's own is (PLAN §7c). One decimal — scaled precision
		// is not detector precision — and 128 × 1.5 landing on 192.0 exactly is the check
		// that the multiplication is the advertised one.
		assert_eq!(rate_label(1.0, None, None, false), "100%");
		assert_eq!(rate_label(0.0, None, None, false), "0%", "the pause end");
		assert_eq!(rate_label(1.5, Some(128.0), None, false), "150% · 192.0");
		assert_eq!(rate_label(0.5, Some(97.46), None, false), "50% · 48.7");

		// And the key on the end of the same readout, which the lock decides the value of.
		assert_eq!(rate_label(1.0, Some(128.0), C, false), "100% · 128.0 · C");
		assert_eq!(rate_label(1.5, Some(128.0), C, true), "150% · 192.0 · C");
		assert_eq!(rate_label(1.5, Some(128.0), C, false), "150% · 192.0 · G");
		assert_eq!(rate_label(1.5, None, C, false), "150% · G", "never scanned");
	}

	#[test]
	fn sync_matches_the_tempo_coming_out_of_the_other_player() {
		// Arrange / Act / Assert: 120 against a 128 playing at 100%, and against a 128 already
		// pushed to 110% — the other's rate counts, because its tempo is what is heard.
		let rate = sync_rate(Some(120.0), Some(128.0), 1.0).expect("in range");
		assert!((rate * 120.0 - 128.0).abs() < 1e-3, "{rate}");
		let rate = sync_rate(Some(120.0), Some(128.0), 1.1).expect("in range");
		assert!((rate * 120.0 - 140.8).abs() < 1e-3, "{rate}");

		// The slider's two ends are rates it really has.
		assert_eq!(sync_rate(Some(87.0), Some(174.0), 1.0), Some(2.0));

		// Nothing to sync on, and nothing the slider can reach: a dead button, not a guess. A
		// `NaN` tempo fails the range test too, and a 0% player would pause this one.
		assert_eq!(sync_rate(None, Some(128.0), 1.0), None, "own unknown");
		assert_eq!(sync_rate(Some(128.0), None, 1.0), None, "other unknown");
		assert_eq!(sync_rate(Some(70.0), Some(174.0), 1.0), None, "past 200%");
		assert_eq!(
			sync_rate(Some(128.0), Some(128.0), 0.0),
			None,
			"other paused"
		);
		assert_eq!(sync_rate(Some(f32::NAN), Some(128.0), 1.0), None, "NaN");
		assert_eq!(sync_rate(Some(0.0), Some(128.0), 1.0), None, "zero tempo");
	}

	#[test]
	fn the_key_moves_with_the_rate_unless_the_lock_is_holding_it() {
		// Arrange / Act / Assert: 150% is 12 × log2(1.5) = 7.02 semitones, a fifth — C to G,
		// and A minor to E minor, the minor-ness travelling with the root.
		assert_eq!(heard_key(C, 1.5, false), Some(key(7, false)), "a fifth up");
		assert_eq!(heard_key(A_MINOR, 1.5, false), Some(key(4, true)), "Em");

		// The lock is exactly the absence of that shift, which is its whole claim.
		assert_eq!(heard_key(C, 1.5, true), C);
		assert_eq!(heard_key(A_MINOR, 0.75, true), A_MINOR);

		// Down an octave is the same key again — the modulo, which a subtraction alone would
		// have turned into a negative root and a panicking index into the note names.
		assert_eq!(heard_key(C, 0.5, false), C, "an octave down");
		assert_eq!(heard_key(C, 0.25, false), C, "two octaves down");

		// Nothing is heard at 0%, so nothing is transposed: the readout keeps the track's own
		// key rather than reporting the pitch of silence.
		assert_eq!(heard_key(C, 0.0, false), C, "the pause end");

		// And a file with no key to find has none at any rate.
		assert_eq!(heard_key(None, 1.5, false), None);
	}

	/// A key, spelled the way the cases above read.
	fn key(root: u8, minor: bool) -> Key {
		Key { root, minor }
	}

	#[test]
	fn the_marks_sit_where_the_music_does_and_nowhere_at_all_without_a_length() {
		// Arrange: four seconds of leader and two of run-out in a two-hundred-second track,
		// which is the shape §14c actually finds.
		let trim = Trim {
			start: secs(4.0),
			end: secs(198.0),
		};

		// Act / Assert: two fractions of the *file*, not of the music.
		let (start, end) = music_span(Some(secs(200.0)), Some(trim)).expect("a measured track");
		assert!((start - 0.02).abs() < 1e-6, "start {start}");
		assert!((end - 0.99).abs() < 1e-6, "end {end}");

		// Nothing to divide by, and nothing to divide: both are a strip with no marks on it
		// rather than marks in the wrong place.
		assert_eq!(music_span(None, Some(trim)), None, "a stream");
		assert_eq!(music_span(Some(secs(200.0)), None), None, "never scanned");
		assert_eq!(music_span(Some(Duration::ZERO), Some(trim)), None, "empty");
	}

	#[test]
	fn a_mark_can_never_be_drawn_off_the_end_of_the_strip() {
		// Arrange: edges past the end of the file, which a stale trim against a re-encoded
		// file would give — the caller is a `draw`, so this has to be a clamp and not a panic.
		let past = Trim {
			start: secs(500.0),
			end: secs(900.0),
		};

		// Act / Assert
		assert_eq!(music_span(Some(secs(200.0)), Some(past)), Some((1.0, 1.0)));
	}

	#[test]
	fn the_playhead_is_a_fraction_or_it_is_not_drawn() {
		// Arrange / Act / Assert: the ordinary case, then the three that must not divide.
		assert_eq!(progress(secs(50.0), Some(secs(200.0))), Some(0.25));
		assert_eq!(progress(secs(50.0), None), None, "a stream");
		assert_eq!(
			progress(Duration::ZERO, Some(Duration::ZERO)),
			None,
			"empty"
		);

		// The playhead can overrun its own total by a tick at the very end, which is a
		// position the app really does produce — 20 times a second, every track.
		assert_eq!(progress(secs(200.05), Some(secs(200.0))), Some(1.0));
	}
}
