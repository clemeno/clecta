//! The two decks together, and the audio they play through (PLAN Q106).
//!
//! `deck` pairs one deck's decision with its effect on the audio (Q48); this owns the pair and the
//! engine, so the app says what a hand did and never which engine to do it to. What is only true of
//! both lives here too: the crossfader, Sync., which deck an unaimed load goes to, the one hand that
//! can be on a record, and what a new audio device has to be told.
//!
//! The app reads a deck by indexing (`decks[id]`) and cannot change one that way: every change is a
//! method, and one the device can refuse returns the line for the status bar.
//!
//! The engine is an `Option` because the app runs without an audio device (PLAN §11), which is also
//! how most of the tests run; the others play through an engine whose mixer the test drains.

use std::ops::Index;
use std::path::Path;
use std::time::Duration;

use crate::audio::Engine;
use crate::deck::{Deck, DeckId, Event, Loop, RATE_FLOOR};
use crate::grid;
use crate::mixer::{self, Curve};
use crate::settings::Settings;
use crate::stretch::Shared;
use crate::waveform::Scan;

pub struct Decks {
	decks: [Deck; 2],
	/// `None` when there is no usable output device.
	engine: Option<Engine>,
	crossfader: f32,
	curve: Curve,
	/// The deck whose nudge is held (Q94). The release that ends it can land anywhere, so the app's
	/// listener for it does not know whose it was.
	nudged: Option<DeckId>,
	/// The deck under a hand, by a press on its lane in the band (Q95), let go the same way.
	held: Option<DeckId>,
}

impl Index<DeckId> for Decks {
	type Output = Deck;

	fn index(&self, id: DeckId) -> &Deck {
		&self.decks[id.index()]
	}
}

impl Decks {
	/// The mixer as the last run left it, on the device there is. `Settings::record_decks` is the
	/// inverse.
	pub fn restored(settings: &Settings, engine: Option<Engine>) -> Self {
		let decks = DeckId::ALL.map(|id| Deck {
			fader: settings.faders[id.index()],
			rate: settings.rates[id.index()],
			key_lock: settings.key_locks[id.index()],
			..Deck::default()
		});
		let mut decks = Self {
			decks,
			engine,
			crossfader: settings.crossfader,
			curve: settings.curve,
			nudged: None,
			held: None,
		};
		decks.tell();
		decks
	}

	pub fn iter(&self) -> impl Iterator<Item = &Deck> {
		self.decks.iter()
	}

	pub fn crossfader(&self) -> f32 {
		self.crossfader
	}

	pub fn curve(&self) -> Curve {
		self.curve
	}

	/// What each deck's audio is multiplied by (PLAN §8), and what the mixer shows beside its fader.
	pub fn gains(&self) -> (f32, f32) {
		let [one, two] = &self.decks;
		mixer::gains(one.fader, two.fader, self.crossfader, self.curve)
	}

	/// Whether there is an audio device to play through.
	pub fn has_device(&self) -> bool {
		self.engine.is_some()
	}

	/// Whether a deck's audio is moving by itself, which its transport does not say: a hand on the
	/// record and the slider's pause end both leave it at Playing (Q95, PLAN §7c).
	pub fn running(&self, id: DeckId) -> bool {
		self.held != Some(id) && self[id].turns()
	}

	/// A deck's live playhead, for the band to read every frame (Q96). `None` with no device.
	pub fn clock(&self, id: DeckId) -> Option<&Shared> {
		self.engine.as_ref().map(|engine| engine.clock(id))
	}

	/// Where a deck is at this moment: the engine's answer, since the last tick's can be 50 ms old.
	fn playhead(&self, id: DeckId) -> Duration {
		self.engine
			.as_ref()
			.map_or(self[id].position, |engine| engine.position(id))
	}

	/// Where a cue point or a loop put down now goes (Q100): on the nearest beat while the track
	/// plays, since a hand is never on it to the millisecond, and exactly where the playhead was
	/// left when it does not, since somebody put it there.
	pub fn here(&self, id: DeckId, tempo: Option<f32>) -> Duration {
		let at = self.playhead(id);
		match self[id].grid(tempo) {
			Some(grid) if self[id].is_playing() => grid.nearest(at),
			_ => at,
		}
	}

	/// Which deck a file lands on when the gesture carries no aim — an OS drop (PLAN §10), and a
	/// double-click in the files pane, which has the same "I did not say where" quality.
	///
	/// Derived from state, so there is no armed flag to hold and nothing to get out of sync with what
	/// the user sees. The order is the point: it never cuts off audible playback while an idle deck
	/// exists.
	///
	/// `ponytail:` both playing means Player 1 loses its track. Arbitrary, but the hover ring says
	/// which before the release, so it is shown rather than surprising. Any other tie-break is one
	/// line and one test away.
	pub fn idle_target(&self) -> DeckId {
		let first = |idle: fn(&Deck) -> bool| DeckId::ALL.into_iter().find(|id| idle(&self[*id]));
		first(|deck| !deck.transport.has_track())
			.or_else(|| first(|deck| !deck.is_playing()))
			.unwrap_or(DeckId::One)
	}

	/// Decode a file into a deck. Its length, or the line saying why not — and then the deck keeps
	/// the track it had (PLAN §7).
	pub fn load(&mut self, id: DeckId, path: &Path) -> Result<Option<Duration>, String> {
		let Some(engine) = &self.engine else {
			return Err("no audio device — press Reconnect audio".to_string());
		};
		// `{error:#}` prints the anyhow chain on one line, which is what turns "cannot decode
		// x.mp4" into "cannot decode x.mp4: unsupported codec".
		let duration = engine
			.load(id, path)
			.map_err(|error| format!("{}: {error:#}", id.label()))?;
		self.decks[id.index()].loaded(path.to_path_buf(), duration);
		Ok(duration)
	}

	pub fn scanned(
		&mut self,
		id: DeckId,
		path: &Path,
		result: Result<Scan, String>,
	) -> Option<String> {
		self.decks[id.index()].scanned(id, path, result)
	}

	pub fn unloaded(&mut self, id: DeckId) {
		self.decks[id.index()].unloaded(id, &self.engine);
	}

	pub fn moved(&mut self, id: DeckId, event: Event) -> Option<String> {
		self.decks[id.index()].moved(id, event, &self.engine)
	}

	pub fn seek(&mut self, id: DeckId, to: Duration) -> Option<String> {
		self.decks[id.index()].seek(id, to, &self.engine)
	}

	/// A click on the strip, which knows a fraction of its width and not a time.
	pub fn seek_fraction(&mut self, id: DeckId, fraction: f32) -> Option<String> {
		// No track, or a stream the decoder could give no length for (PLAN §7): nothing for a
		// fraction to be a fraction of. The strip declines to send one then, but the message can
		// outlive the frame that produced it.
		let total = self[id].track.as_ref()?.duration?;
		// A range test rather than a clamp: `f32::clamp` passes a `NaN` through, and
		// `Duration::mul_f32` panics on one.
		if !(0.0..=1.0).contains(&fraction) {
			return None;
		}
		self.seek(id, total.mul_f32(fraction))
	}

	pub fn rated(&mut self, id: DeckId, rate: f32) {
		self.decks[id.index()].rated(id, rate, &self.engine);
	}

	pub fn locked(&mut self, id: DeckId, on: bool) {
		self.decks[id.index()].locked(id, on, &self.engine);
	}

	/// The rate that makes this deck's tempo the other's (Q93): the other's tempo as it comes out,
	/// divided by this track's own.
	///
	/// `None` when it cannot be done honestly: a tempo not known on either side, or a rate the slider
	/// does not have — past 200%, or under the floor, where it would pause this deck instead.
	pub fn sync_rate(&self, id: DeckId, own: Option<f32>, other: Option<f32>) -> Option<f32> {
		let rate = other? * self[id.other()].rate / own?;
		(RATE_FLOOR..=2.0).contains(&rate).then_some(rate)
	}

	/// Sync. (Q93, Q94): this deck's rate set so its tempo is the other's, and — while both play —
	/// its playhead moved at most half a beat, so its beats fall on the other's.
	///
	/// Only while both play, because a phase is a place in time: lined up against a paused deck, the
	/// beats would be out again the moment either started. Beats, not bars: which beat starts a bar
	/// is a guess (PLAN §14f).
	pub fn sync(&mut self, id: DeckId, own: Option<f32>, other: Option<f32>) -> Option<String> {
		let rate = self.sync_rate(id, own, other)?;
		self.rated(id, rate);

		if !self.iter().all(Deck::is_playing) {
			return None;
		}
		// Both playheads read together: the two have to be from the same instant.
		let (at, other_at) = (self.playhead(id), self.playhead(id.other()));
		let theirs = self[id.other()].grid(other)?;
		let to = self[id].grid(own)?.aligned(at, theirs, other_at)?;
		// In a loop, the same beat of it: half a beat back from its first is out of it (Q101).
		let looping = self[id].looping;
		self.seek(id, looping.map_or(to, |looping| looping.around(to)))
	}

	/// A nudge pressed (Q94), until `let_go`.
	pub fn nudged(&mut self, id: DeckId, bend: f32) {
		self.decks[id.index()].bent(id, bend, &self.engine);
		self.nudged = Some(id);
	}

	/// A hand on a deck's lane in the band (Q95), until `let_go`.
	pub fn held(&mut self, id: DeckId) {
		self.decks[id.index()].held(id, true, &self.engine);
		self.held = Some(id);
	}

	/// The button came up, wherever that was: a nudged deck is back on its slider's rate, and a held
	/// one plays on from where it was left.
	pub fn let_go(&mut self) {
		if let Some(id) = self.nudged.take() {
			self.decks[id.index()].bent(id, 1.0, &self.engine);
		}
		if let Some(id) = self.held.take() {
			self.decks[id.index()].held(id, false, &self.engine);
		}
	}

	/// A lane dragged to `to` and released (Q95, Q97).
	pub fn scrubbed(&mut self, id: DeckId, to: Duration) -> Option<String> {
		// A scratched record (Q98) is wherever the hand really left it, which the engine has been
		// publishing all along — a few milliseconds from what the lane drew, and those would be
		// heard as a jump at the release.
		let scratched = self.held == Some(id) && self[id].turns();
		let to = if scratched && self.has_device() {
			self.playhead(id)
		} else {
			to
		};
		// Past the end is the end: the lane that was dragged does not know how long the file is, and
		// the deck does when the decoder could say.
		let end = self[id].track.as_ref().and_then(|track| track.duration);
		self.seek(id, end.map_or(to, |end| to.min(end)))
	}

	/// The Loop button (Q101): out of the loop, or into one from `here`, as many beats long as the
	/// button says. Nothing for a track whose tempo nobody knows.
	pub fn looped(&mut self, id: DeckId, tempo: Option<f32>) -> Option<String> {
		if self[id].looping.is_some() {
			self.decks[id.index()].go_straight(id, &self.engine);
			return None;
		}
		let looping = Loop {
			start: self.here(id, tempo),
			beat: grid::beat(tempo?)?,
			beats: self[id].loop_beats,
		};
		self.go_round(id, looping)
	}

	/// Another length for the loop, or for the next one when there is none.
	pub fn loop_sized(&mut self, id: DeckId, beats: f64) -> Option<String> {
		if let Some(looping) = self[id].looping {
			return self.go_round(id, Loop { beats, ..looping });
		}
		self.decks[id.index()].loop_beats = beats;
		None
	}

	/// The loop a beat later, or a beat earlier (Q102).
	pub fn loop_moved(&mut self, id: DeckId, later: bool) -> Option<String> {
		let looping = self[id].looping?.moved(later)?;
		self.go_round(id, looping)
	}

	fn go_round(&mut self, id: DeckId, looping: Loop) -> Option<String> {
		self.decks[id.index()].go_round(id, looping, &self.engine)
	}

	pub fn faded(&mut self, id: DeckId, fader: f32) {
		self.decks[id.index()].fader = fader;
		self.tell_gains();
	}

	pub fn crossfaded(&mut self, crossfader: f32) {
		self.crossfader = crossfader;
		self.tell_gains();
	}

	pub fn curved(&mut self, curve: Curve) {
		self.curve = curve;
		self.tell_gains();
	}

	/// The tick (PLAN §4): read where every playing deck is, and name each one whose track is over,
	/// with the line for the status bar if the device had something to say. It is stopped at the top
	/// of its track by then, for the handover to replace it.
	///
	/// Over is the file run out — there is no end-of-track callback in rodio, so an empty player on
	/// the tick is the signal (PLAN §7) — or the *other* end of a track (PLAN §7b): `cuts_early`
	/// says the music has stopped, and the queue behind this deck asked not to sit through the
	/// run-out. Never out of a loop: one put over a track's last bars is there to hold it.
	pub fn poll(
		&mut self,
		cuts_early: impl Fn(DeckId, &Path, Duration) -> bool,
	) -> Vec<(DeckId, Option<String>)> {
		let Some(engine) = &self.engine else {
			return Vec::new();
		};

		let mut over = Vec::new();
		for id in DeckId::ALL {
			let deck = &mut self.decks[id.index()];
			if !deck.is_playing() {
				continue;
			}
			if engine.finished(id) {
				over.push((id, deck.ended(id, &self.engine)));
				continue;
			}
			deck.position = engine.position(id);
			if deck.looping.is_none()
				&& let Some(track) = &deck.track
				&& cuts_early(id, &track.path, deck.position)
			{
				// **Stop**, not `Ended`: nothing has been consumed here — the file is still in the
				// player and still playing — so it is the same rewind the button does. Doing nothing
				// would leave the tail audible under the next track if its load failed.
				over.push((id, deck.moved(id, Event::Stop, &self.engine)));
			}
		}
		over
	}

	/// The audio device went, and nothing replaced it (Q89): both decks pause where they stand, and
	/// the model keeps the place, which is what `reopened` goes back to. Whether there was one to
	/// lose.
	pub fn device_lost(&mut self) -> bool {
		if self.engine.take().is_none() {
			return false;
		}
		for (id, deck) in DeckId::ALL.into_iter().zip(&mut self.decks) {
			if deck.is_playing() {
				deck.moved(id, Event::Pause, &None);
			}
		}
		true
	}

	/// A new audio device (PLAN §11, Q89): both tracks go back where they were, paused. The line for
	/// the status bar if one would not.
	pub fn reopened(&mut self, engine: Engine) -> Option<String> {
		self.engine = Some(engine);
		self.tell();
		DeckId::ALL
			.into_iter()
			.filter_map(|id| self[id].reopened(id, &self.engine))
			.last()
	}

	/// Tell a device that knows nothing yet what the faders, the sliders and the locks say. A fresh
	/// `Engine` runs both players at the track's own speed with no lock, so without this the model
	/// would read 150% while the audio ran at 100% (PLAN §7c). Through the same methods a slider
	/// moving goes through, so a rate at its pause end stays paused.
	fn tell(&mut self) {
		self.tell_gains();
		for id in DeckId::ALL {
			self.locked(id, self[id].key_lock);
			self.rated(id, self[id].rate);
		}
	}

	/// Both gains at once, after anything that can change one, because the crossfader always changes
	/// both (PLAN §8).
	fn tell_gains(&self) {
		if let Some(engine) = &self.engine {
			engine.set_gains(self.gains());
		}
	}
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;

	use super::*;
	use crate::audio::tests::{drained, wav};
	use crate::deck::{Track, Transport};

	/// Both decks with no audio device, each in a transport state and with a track whenever the state
	/// implies one, whose first beat is its first sample.
	fn silent(transports: [Transport; 2]) -> Decks {
		let mut decks = Decks::restored(&Settings::default(), None);
		for (deck, transport) in decks.decks.iter_mut().zip(transports) {
			deck.transport = transport;
			deck.track = transport.has_track().then(|| Track {
				path: PathBuf::from("/music/track.mp3"),
				name: "track.mp3".to_string(),
				duration: Some(Duration::from_secs(100)),
				tempo: None,
				key: None,
			});
			deck.rhythm.downbeat = Some(Duration::ZERO);
		}
		decks
	}

	const PLAYING: [Transport; 2] = [Transport::Playing, Transport::Playing];

	fn close(one: Duration, other: Duration) -> bool {
		one.abs_diff(other) < Duration::from_micros(1)
	}

	#[test]
	fn sync_matches_the_tempo_coming_out_of_the_other_player() {
		// Arrange: the other deck's slider where each case wants it.
		let sync_rate = |own, other, other_rate| {
			let mut decks = silent(PLAYING);
			decks.rated(DeckId::Two, other_rate);
			decks.sync_rate(DeckId::One, own, other)
		};

		// Act / Assert: 120 against a 128 playing at 100%, and against a 128 already pushed to
		// 110% — the other's rate counts, because its tempo is what is heard.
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
	fn sync_moves_the_playhead_only_while_both_play_and_never_out_of_a_loop() {
		// Arrange: 120 BPM at 10.1 s, a fifth of a beat past one, against 60 BPM exactly on one.
		let at = |transports| {
			let mut decks = silent(transports);
			decks.decks[0].position = Duration::from_millis(10_100);
			decks.decks[1].position = Duration::from_secs(20);
			decks
		};
		let (own, other) = (Some(120.0), Some(60.0));

		// Act / Assert: half the rate, and back onto the beat.
		let mut decks = at(PLAYING);
		assert_eq!(decks.sync(DeckId::One, own, other), None);
		assert_eq!(decks[DeckId::One].rate, 0.5);
		assert!(close(decks[DeckId::One].position, Duration::from_secs(10)));

		// Against a paused deck the rate alone: a phase lined up now is gone when either starts.
		let mut decks = at([Transport::Playing, Transport::Paused]);
		decks.sync(DeckId::One, own, other);
		assert_eq!(decks[DeckId::One].rate, 0.5);
		assert_eq!(decks[DeckId::One].position, Duration::from_millis(10_100));

		// In a loop that starts a little after that beat, the same beat of the loop.
		let mut decks = at(PLAYING);
		decks.decks[0].looping = Some(Loop {
			start: Duration::from_millis(10_050),
			beat: Duration::from_millis(500),
			beats: 4.0,
		});
		decks.sync(DeckId::One, own, other);
		assert!(close(decks[DeckId::One].position, Duration::from_secs(12)));
		assert!(decks[DeckId::One].looping.is_some(), "still going round");

		// And a tempo nobody knows moves nothing at all.
		let mut decks = at(PLAYING);
		decks.sync(DeckId::One, None, other);
		assert_eq!(decks[DeckId::One].rate, 1.0);
	}

	#[test]
	fn the_loop_button_starts_on_the_beat_while_playing_and_where_it_was_left_when_not() {
		let start = |transport, tempo| {
			let mut decks = silent([transport, Transport::Empty]);
			decks.decks[0].position = Duration::from_millis(10_100);
			decks.looped(DeckId::One, tempo);
			decks[DeckId::One].looping.map(|looping| looping.start)
		};

		// Act / Assert
		let playing = start(Transport::Playing, Some(120.0)).expect("a loop");
		assert!(close(playing, Duration::from_secs(10)), "{playing:?}");
		let paused = start(Transport::Paused, Some(120.0));
		assert_eq!(paused, Some(Duration::from_millis(10_100)));
		assert_eq!(start(Transport::Playing, None), None, "no tempo, no beats");

		// The size beside the button is the next loop's while there is none, and the loop's own
		// while there is; the button pressed again lets out, and keeps the size.
		let mut decks = silent(PLAYING);
		decks.loop_moved(DeckId::One, true);
		decks.loop_sized(DeckId::One, 2.0);
		assert_eq!(decks[DeckId::One].looping, None, "nothing to size or move");
		decks.looped(DeckId::One, Some(120.0));
		decks.loop_moved(DeckId::One, true);
		decks.loop_sized(DeckId::One, 8.0);
		let expected = Loop {
			start: Duration::from_millis(500),
			beat: Duration::from_millis(500),
			beats: 8.0,
		};
		assert_eq!(decks[DeckId::One].looping, Some(expected));
		decks.looped(DeckId::One, Some(120.0));
		assert_eq!(decks[DeckId::One].looping, None);
		assert_eq!(decks[DeckId::One].loop_beats, 8.0);
	}

	#[test]
	fn a_click_on_the_strip_that_is_no_place_in_the_track_moves_nothing() {
		// Arrange / Act / Assert
		let mut decks = silent(PLAYING);
		decks.seek_fraction(DeckId::One, 0.25);
		assert_eq!(decks[DeckId::One].position, Duration::from_secs(25));
		for fraction in [-0.1, 1.1, f32::NAN] {
			decks.seek_fraction(DeckId::One, fraction);
			assert_eq!(decks[DeckId::One].position, Duration::from_secs(25));
		}
	}

	/// A minute of silence, playing on Player 1 through an engine that is drained far faster than a
	/// device would, and what stops the drain. A file per test, since they run at once.
	fn playing(name: &str) -> (Decks, PathBuf, impl FnOnce()) {
		const RATE: u32 = 8_000;
		let path = std::env::temp_dir().join(name);
		std::fs::write(&path, wav(&vec![0; RATE as usize * 60], RATE)).expect("the fixture");
		let (engine, _, stop) = drained(RATE);
		let mut decks = Decks::restored(&Settings::default(), Some(engine));
		let length = decks.load(DeckId::One, &path).expect("loading the fixture");
		assert_eq!(length, Some(Duration::from_secs(60)));
		decks.moved(DeckId::One, Event::Play);
		(decks, path, move || drop(stop()))
	}

	/// Ticks until a deck's track is over.
	fn until_over(
		decks: &mut Decks,
		cuts_early: impl Fn(DeckId, &Path, Duration) -> bool,
	) -> Vec<(DeckId, Option<String>)> {
		loop {
			let over = decks.poll(&cuts_early);
			if !over.is_empty() {
				return over;
			}
			std::thread::yield_now();
		}
	}

	#[test]
	fn the_tick_names_a_track_that_is_over_and_it_can_play_again() {
		// Arrange
		let (mut decks, path, stop) = playing("clecta-decks-over.wav");

		// Act / Assert: run out, and put back: stopped at the top, with a Play that plays.
		let whole = |_, _: &Path, _| false;
		for _ in 0..2 {
			assert_eq!(until_over(&mut decks, whole), [(DeckId::One, None)]);
			assert_eq!(decks[DeckId::One].transport, Transport::Stopped);
			assert_eq!(decks[DeckId::One].position, Duration::ZERO);
			decks.moved(DeckId::One, Event::Play);
		}

		// Cut where the music stops, and not while a loop holds it there.
		decks.looped(DeckId::One, Some(120.0));
		assert_eq!(decks.poll(|_, _, _| true), []);
		decks.looped(DeckId::One, Some(120.0));
		let cut = until_over(&mut decks, |id, track, at| {
			id == DeckId::One && track == path && at > Duration::ZERO
		});
		assert_eq!(cut, [(DeckId::One, None)]);
		assert_eq!(decks[DeckId::One].transport, Transport::Stopped);

		stop();
		let _ = std::fs::remove_file(&path);
	}

	#[test]
	fn a_held_record_stays_where_the_hand_left_it() {
		// Arrange: playing, then under the hand.
		let (mut decks, path, stop) = playing("clecta-decks-held.wav");
		assert!(decks.running(DeckId::One));
		decks.held(DeckId::One);
		assert!(!decks.running(DeckId::One), "the hand has it");
		assert!(decks[DeckId::One].is_playing(), "and the transport says so");

		// Act: released where the lane drew it, which for a scratch is not where it is.
		decks.scrubbed(DeckId::One, Duration::from_secs(59));
		let left = decks[DeckId::One].position;
		decks.let_go();

		// Assert
		assert!(left < Duration::from_secs(59), "{left:?} is the drawing's");
		assert!(decks.running(DeckId::One), "playing on");

		// A paused deck's drag is a silent cue, and goes where it was drawn, or to the end.
		decks.moved(DeckId::One, Event::Pause);
		decks.held(DeckId::One);
		decks.scrubbed(DeckId::One, Duration::from_secs(30));
		assert_eq!(decks[DeckId::One].position, Duration::from_secs(30));
		decks.scrubbed(DeckId::One, Duration::from_secs(90));
		assert_eq!(decks[DeckId::One].position, Duration::from_secs(60));

		stop();
		let _ = std::fs::remove_file(&path);
	}

	#[test]
	fn a_new_device_is_told_everything_the_decks_say() {
		// Arrange: half a minute in, at 150% under the lock.
		let (mut decks, path, stop) = playing("clecta-decks-device.wav");
		decks.moved(DeckId::One, Event::Pause);
		decks.rated(DeckId::One, 1.5);
		decks.locked(DeckId::One, true);
		decks.seek(DeckId::One, Duration::from_secs(30));
		decks.moved(DeckId::One, Event::Play);

		// Act: the device goes, once.
		assert!(decks.device_lost());
		assert!(!decks.device_lost(), "there was none left to lose");
		stop();
		assert!(!decks.has_device());
		assert_eq!(decks[DeckId::One].transport, Transport::Paused);
		assert!(decks.load(DeckId::Two, &path).is_err());
		assert!(!decks[DeckId::Two].transport.has_track());

		// And another comes.
		let (engine, _, stop) = drained(8_000);
		assert_eq!(decks.reopened(engine), None);

		// Assert: it stands where the model says, paused, with the slider and the lock it had.
		let clock = decks.clock(DeckId::One).expect("a device");
		assert!(clock.position().abs_diff(Duration::from_secs(30)) < Duration::from_millis(1));
		assert_eq!((clock.rate(), clock.locked()), (1.5, true));
		assert_eq!(decks[DeckId::One].transport, Transport::Paused);
		assert!(!decks.running(DeckId::One));

		drop(stop());
		let _ = std::fs::remove_file(&path);
	}

	#[test]
	fn an_unaimed_load_prefers_an_empty_player_then_an_idle_one() {
		use Transport::{Empty, Paused, Playing, Stopped};

		// Arrange / Act / Assert: the table from PLAN §12, case for case.
		for (one, two, target, why) in [
			(Empty, Empty, DeckId::One, "both empty"),
			(Stopped, Empty, DeckId::Two, "one loaded, two empty"),
			(Empty, Stopped, DeckId::One, "one empty, two loaded"),
			(Playing, Paused, DeckId::Two, "never interrupt the playing"),
			(Paused, Playing, DeckId::One, "the same, mirrored"),
			(Playing, Playing, DeckId::One, "arbitrary but total"),
		] {
			assert_eq!(silent([one, two]).idle_target(), target, "{why}");
		}

		// And the invariant rather than the table, over every pairing of the four states.
		for one in [Empty, Stopped, Playing, Paused] {
			for two in [Empty, Stopped, Playing, Paused] {
				let decks = silent([one, two]);
				assert!(
					!decks[decks.idle_target()].is_playing() || decks.iter().all(Deck::is_playing),
					"{one:?} + {two:?} chose a playing player with an idle one available"
				);
			}
		}
	}
}
