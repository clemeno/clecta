//! One player's model (PLAN §7): which of the two it is, what is loaded, and where the
//! transport sits.
//!
//! Free of rodio and iced. The transport is a pure `transition` function, which is what
//! stops "what should Pause do to a stopped player?" from being answered differently in
//! three places — and the methods that *pair* that decision with the audio take the engine as
//! an `Option`, so passing `None` leaves the state machine and nothing else. Every edge is
//! therefore still checkable with no audio device in the room (PLAN §12, Q48).
//!
//! It names `audio::Engine`, which names rodio; it does not name rodio. The seam is that the
//! only module that knows what a `rodio::Player` is remains `audio`.
//!
//! `idle_target` lives here too, at the bottom: which player a load that names none goes to —
//! a double click, or a drop from outside released over no player (PLAN §10).
//!
//! The type is `Deck`, not `Player`, because rodio's playback handle is already called
//! `Player`. The *user's* word for the two halves is still "Player 1" / "Player 2", which
//! is what `DeckId::label` returns (PLAN §5).

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::audio::Engine;
use crate::waveform::{Key, Rhythm, Scan};

/// Which of the two players.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeckId {
	One,
	Two,
}

impl DeckId {
	/// Both of them, in the order they are drawn. Saves writing the pair out at every
	/// call site that has to touch each player in turn.
	pub const ALL: [DeckId; 2] = [DeckId::One, DeckId::Two];

	/// Index into a two-element array of anything per-deck.
	pub fn index(self) -> usize {
		match self {
			DeckId::One => 0,
			DeckId::Two => 1,
		}
	}

	/// The player across from this one, which Sync. matches (Q93).
	pub fn other(self) -> Self {
		match self {
			DeckId::One => DeckId::Two,
			DeckId::Two => DeckId::One,
		}
	}

	/// What the user calls this player, in a sentence or on a button. Its panel, its lane and its
	/// fader show `number` alone, large.
	pub fn label(self) -> &'static str {
		match self {
			DeckId::One => "Player 1",
			DeckId::Two => "Player 2",
		}
	}

	pub fn number(self) -> usize {
		self.index() + 1
	}
}

/// The transport state machine of PLAN §7, with `Empty` for "nothing loaded yet".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Transport {
	#[default]
	Empty,
	Stopped,
	Playing,
	Paused,
}

impl Transport {
	/// Whether a track is loaded at all. Every transport button is dead without one.
	pub fn has_track(self) -> bool {
		self != Transport::Empty
	}
}

/// Everything that can move the transport. `Ended` is not a button: it is the polled
/// `Player::empty()` going true, which is the only end-of-track signal rodio gives
/// (PLAN §4). Neither is `Seeked` — it is a click on the waveform or one of the two jump
/// buttons above it (PLAN §14b, §14c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
	Loaded,
	Play,
	Pause,
	Stop,
	Ended,
	Seeked,
}

/// The whole state machine, in one place and with no `self`.
///
/// Two rules make the table read the way it does: a successful load always lands on
/// `Stopped` (loading is not playing, PLAN §7), and an empty player ignores every
/// transport event, because there is nothing to play.
pub fn transition(state: Transport, event: Event) -> Transport {
	match (state, event) {
		(_, Event::Loaded) => Transport::Stopped,
		(Transport::Empty, _) => Transport::Empty,
		(_, Event::Play) => Transport::Playing,
		(_, Event::Stop) => Transport::Stopped,
		(Transport::Playing, Event::Pause) => Transport::Paused,
		(Transport::Playing, Event::Ended) => Transport::Stopped,
		// A seek leaves the transport alone (Q14) — except from `Stopped`, which in this app
		// means *at the top of the track*: it is what Stop rewinds to and what every load
		// lands on, so a player labelled "stopped" sitting at 1:30 is the label lying about
		// where Play would start. The edge lived in `app.rs` until Q48 and is here now,
		// because a transport edge that the state machine has never heard of is a transport
		// edge nothing can check.
		(Transport::Stopped, Event::Seeked) => Transport::Paused,
		// Pausing a stopped player, a track ending on a player that is not playing, a seek on
		// one that is already going: all events arriving for a state that has moved past them.
		(_, Event::Pause | Event::Ended | Event::Seeked) => state,
	}
}

/// A stretch of the track a player goes round (Q101): so many beats from `start`, or a half, a
/// quarter and so on of one (Q103), so that every round lands in time with the last.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loop {
	pub start: Duration,
	/// How long one beat of the track is.
	pub beat: Duration,
	/// A power of two, which halving and doubling keep exact.
	pub beats: f64,
}

impl Loop {
	/// The longest loop, in beats: eight bars, the length of a phrase in most dance music.
	pub const LONGEST: f64 = 32.0;

	/// The shortest, 15 ms at 125 BPM: a buzz rather than a rhythm (Q103).
	pub const SHORTEST: f64 = 1.0 / 32.0;

	/// A size as the button says it: `4`, or `1/4`.
	pub fn size(beats: f64) -> String {
		if beats < 1.0 {
			format!("1/{}", 1.0 / beats)
		} else {
			beats.to_string()
		}
	}

	pub fn length(self) -> Duration {
		self.beat.mul_f64(self.beats)
	}

	pub fn end(self) -> Duration {
		self.start + self.length()
	}

	pub fn contains(self, at: Duration) -> bool {
		(self.start..self.end()).contains(&at)
	}

	/// The same loop a beat later, or a beat earlier (Q102). `None` before the track's start.
	pub fn moved(self, later: bool) -> Option<Self> {
		let start = if later {
			self.start + self.beat
		} else {
			self.start.checked_sub(self.beat)?
		};
		Some(Self { start, ..self })
	}

	/// The place in the loop that is a whole number of rounds from `at`: the same beat, and the
	/// same place in it.
	pub fn around(self, at: Duration) -> Duration {
		let length = self.length().as_secs_f64();
		let into = (at.as_secs_f64() - self.start.as_secs_f64()).rem_euclid(length);
		self.start + Duration::try_from_secs_f64(into).unwrap_or_default()
	}
}

/// What is loaded in a player.
#[derive(Debug, Clone)]
pub struct Track {
	pub path: PathBuf,
	/// The file name, kept as its own field because the view needs it every frame and
	/// `Path::file_name` returns an `OsStr` that has to be re-converted each time.
	pub name: String,
	/// `None` when the decoder cannot work one out — a real case for a stream, and the
	/// reason the time readout has to handle a missing total (PLAN §7).
	pub duration: Option<Duration>,
	/// The detected tempo, for the rate slider's readout (PLAN §7c). `None` until the
	/// track's own scan lands — the same moment the strip fills in.
	pub tempo: Option<f32>,
	/// The detected key (PLAN §14e), for the same readout, and transposed by it when the lock
	/// is off. `None` until the scan lands, or when the file has no key to find.
	pub key: Option<Key>,
}

/// One player, as the app models it.
#[derive(Debug)]
pub struct Deck {
	pub transport: Transport,
	pub track: Option<Track>,
	/// Last polled playhead. The decoder's position, which leads the speaker by the
	/// device buffer (PLAN §7) — fine for a readout.
	pub position: Duration,
	/// This player's volume fader, 0..=1. Not a gain: `mixer::gains` tapers it and folds
	/// the crossfader in (PLAN §8).
	pub fader: f32,
	/// The loaded track's amplitude scan, drawn by `ui::waveform` (PLAN §14a).
	///
	/// Empty until it lands: the scan decodes the whole file on a thread of its own and a
	/// long track takes a good fraction of a second. Empty also covers a scan that failed,
	/// which is a case the notice line has already explained — a player with no waveform
	/// still plays.
	pub peaks: Vec<f32>,
	/// The loaded track's rhythm close up, drawn by `ui::rhythm` in the band above the players
	/// (PLAN §14f). Cleared and filled at exactly the moments `peaks` is, for the same reason:
	/// nothing of the outgoing track may scroll past the incoming one's playhead.
	pub rhythm: Rhythm,
	/// A scan is running for this player right now, which is what makes the strip animate.
	///
	/// Not derivable from `peaks` being empty: so is an empty player, and so is one whose
	/// scan failed, and neither of those should be shown as working.
	pub scanning: bool,
	/// The tempo slider (PLAN §7c), 0..=2 with 1.0 as the track's own speed. A physical
	/// fader like `fader` above: it survives loads and unloads, and it is not track state.
	pub rate: f32,
	/// Master tempo / key lock (PLAN §7c): the slider changes the tempo alone, and the key
	/// stays put. A switch with the same lifetime as the slider it changes the meaning of.
	pub key_lock: bool,
	/// The loop the player is going round (Q101), while it is.
	pub looping: Option<Loop>,
	/// How many beats the next loop is, which the buttons beside it halve and double. A switch
	/// like the two above: it survives loads.
	pub loop_beats: f64,
}

impl Default for Deck {
	fn default() -> Self {
		Self {
			transport: Transport::Empty,
			track: None,
			position: Duration::ZERO,
			// Wide open, not zero. A player that starts silent reads as broken.
			fader: 1.0,
			peaks: Vec::new(),
			rhythm: Rhythm::default(),
			scanning: false,
			// The track's own speed, for the same reason the fader starts open.
			rate: 1.0,
			// Off, which is honest varispeed: the lock is the feature you switch on.
			key_lock: false,
			looping: None,
			// A bar.
			loop_beats: 4.0,
		}
	}
}

/// Below this, the rate slider means **pause**: its 0% end is a stopped record, not a very
/// slow one. The gate lives on the deck rather than in the engine because it is a transport
/// rule — the same pairing as every other decision here (Q48) — and rodio is kept away from
/// a speed of zero, which its position arithmetic divides by.
pub const RATE_FLOOR: f32 = 0.005;

impl Deck {
	/// The track name, or the placeholder the empty player shows.
	pub fn title(&self) -> &str {
		match &self.track {
			Some(track) => &track.name,
			None => "── no track ──",
		}
	}

	pub fn is_playing(&self) -> bool {
		self.transport == Transport::Playing
	}

	/// Move the transport, and make the audio agree (Q48).
	///
	/// The pure decision and the effect it implies, paired **here** and nowhere else. They used
	/// to be re-paired by hand in four places in `update`, which is how the seek grew an edge
	/// the state machine had never heard of.
	///
	/// Returns the line for the status bar when the device refused, and `None` otherwise. A
	/// returned error does **not** stop the transport moving: a stream that will not rewind is
	/// still a player the user pressed Stop on, and leaving the button lit would be a second
	/// wrong answer on top of the device's.
	///
	/// `engine` is an `Option` because the app runs without an audio device (PLAN §11) — which
	/// is also what makes every edge of this checkable with nothing plugged in: pass `None` and
	/// what is left is the state machine.
	pub fn moved(&mut self, id: DeckId, event: Event, engine: &Option<Engine>) -> Option<String> {
		let next = transition(self.transport, event);
		if next == self.transport && self.transport == Transport::Empty {
			return None;
		}

		// Both go to the top of the track, which is out of the loop — and out of it first, or the
		// audio thread would go back into it from there.
		if matches!(event, Event::Stop | Event::Ended) {
			self.go_straight(id, engine);
		}

		let outcome = match (engine, event) {
			(Some(engine), Event::Play) => {
				// The rate slider's 0% end (PLAN §7c): the transport says Playing — the
				// slider is why nothing sounds, and it says so — but the device stays
				// paused, and `rated` starts it the moment the slider leaves the floor.
				if self.rate >= RATE_FLOOR {
					engine.play(id);
				}
				Ok(())
			}
			(Some(engine), Event::Pause) => {
				engine.pause(id);
				Ok(())
			}
			(Some(engine), Event::Stop) => self
				.track
				.as_ref()
				.map_or(Ok(()), |track| engine.stop(id, &track.path)),
			_ => Ok(()),
		};

		self.transport = next;
		// Both ends of a track land at the top of it. `Stop` is the button and `Ended` is the
		// file running out, and they were zeroing the playhead in three separate places before
		// this — with `Ended` doing it in two of them and not in the third.
		if matches!(event, Event::Stop | Event::Ended) {
			self.position = Duration::ZERO;
		}

		outcome
			.err()
			.map(|error| format!("{}: {error:#}", id.label()))
	}

	/// Move the playhead, which is what both gestures come down to: the strip works in
	/// fractions of a width, the two buttons above it work in seconds (PLAN §14b, §14c).
	///
	/// The position is set here rather than left to the tick, which runs only while something
	/// plays: a paused player would otherwise keep drawing its old playhead until it was
	/// started again, and clicking a strip that visibly does nothing is worse than not clicking.
	///
	/// A device that refuses leaves the playhead where it was — the model must not claim a move
	/// the audio did not make.
	pub fn seek(&mut self, id: DeckId, to: Duration, engine: &Option<Engine>) -> Option<String> {
		// Nothing to seek in, and nothing that would show the result. Unreachable from the two
		// gestures today — the strip needs a length to work a fraction out of and the jump
		// buttons are dead — but a playhead moving inside an empty player is the kind of thing
		// only a guard here can promise, since both those reasons live in other files.
		if !self.transport.has_track() {
			return None;
		}

		// A place outside the loop is a way out of it (Q101). Before the seek, not after: the
		// audio thread would go straight back in from any place past the loop's end.
		let looping = self.looping.filter(|looping| looping.contains(to));
		if looping.is_none() {
			self.go_straight(id, engine);
		}

		if let Some(engine) = engine
			&& let Some(track) = &self.track
			&& let Err(error) = engine.seek(id, to, &track.path)
		{
			return Some(format!("{}: {error:#}", id.label()));
		}

		// A stream that cannot seek back was opened afresh, and has forgotten its loop. Only then:
		// a drag along the strip is a seek per move, and each would decode the loop again.
		if let (Some(looping), Some(engine), Some(track)) = (looping, engine, &self.track)
			&& !engine.goes_round(id)
		{
			engine.go_round(id, &track.path, looping);
		}

		self.position = to;
		self.transport = transition(self.transport, Event::Seeked);
		None
	}

	/// Go round a loop, or round one of another length from the same start (Q101). Returns the
	/// notice for one that would run past the end of the track, which changes nothing: the file
	/// would end in the middle of it, and hand over.
	pub fn go_round(
		&mut self,
		id: DeckId,
		looping: Loop,
		engine: &Option<Engine>,
	) -> Option<String> {
		let track = self.track.as_ref()?;
		if track.duration.is_some_and(|length| looping.end() > length) {
			return Some(format!(
				"{}: the track ends before Loop {} does",
				id.label(),
				Loop::size(looping.beats)
			));
		}
		if let Some(engine) = engine {
			engine.go_round(id, &track.path, looping);
		}
		self.looping = Some(looping);
		self.loop_beats = looping.beats;
		None
	}

	/// Out of the loop, if there is one (Q101): the track plays on from where it is.
	pub fn go_straight(&mut self, id: DeckId, engine: &Option<Engine>) {
		if self.looping.take().is_some()
			&& let Some(engine) = engine
		{
			engine.go_straight(id);
		}
	}

	/// The rate slider moved (PLAN §7c): remember where it sits, and make the audio agree.
	///
	/// The same pairing as `moved` (Q48), with the same `Option` for the same reason. Two
	/// rules live here and nowhere else. At the floor the slider means **pause** — the device
	/// is paused rather than run at a speed rodio's arithmetic cannot hold, while the
	/// transport keeps saying Playing, because the slider is the visible reason for the
	/// silence and pulling it back up is the whole gesture. And above the floor, a playing
	/// player is started again, which is what ends that gesture.
	pub fn rated(&mut self, id: DeckId, rate: f32, engine: &Option<Engine>) {
		self.rate = rate;
		let Some(engine) = engine else {
			return;
		};

		if rate < RATE_FLOOR {
			engine.pause(id);
		} else {
			engine.set_rate(id, rate);
			if self.is_playing() {
				engine.play(id);
			}
		}
	}

	/// A nudge held, or let go with a `bend` of 1.0 (Q94): the audio runs at the slider's rate
	/// times `bend`, while the slider, its readout and the saved rate stay where they were — the
	/// nudge is a hand on the record, not a new setting. Nothing at the slider's pause end,
	/// which a nudge must not start.
	pub fn bent(&self, id: DeckId, bend: f32, engine: &Option<Engine>) {
		if let Some(engine) = engine
			&& self.rate >= RATE_FLOOR
		{
			engine.set_rate(id, self.rate * bend);
		}
	}

	/// A playing player's record taken hold of by a press on its lane, or let go (Q95, Q98):
	/// under the hand it plays what the hand does — still is silent, a drag is a scratch — while
	/// the transport goes on saying Playing, the same rule as the slider's pause end: the hand
	/// on the lane is the visible reason for the sound, and lifting it is the rest of the
	/// gesture. Nothing is taken hold of on a player that is not playing, or that the slider
	/// is already holding at its pause end. Letting go is unconditional, so a hand can never be
	/// left on a record whose player stopped playing under it.
	pub fn held(&self, id: DeckId, on: bool, engine: &Option<Engine>) {
		let Some(engine) = engine else {
			return;
		};
		if !on {
			engine.let_go(id);
		} else if self.is_playing()
			&& self.rate >= RATE_FLOOR
			&& let Some(track) = &self.track
		{
			engine.grab(id, &track.path);
		}
	}

	/// The key lock flipped (PLAN §7c): remember it, and hand the tempo job to whichever
	/// side now owns it — the wrapper's stretch under the lock, the speed stage without.
	/// The same pairing as `rated`, for the same reason.
	pub fn locked(&mut self, id: DeckId, on: bool, engine: &Option<Engine>) {
		self.key_lock = on;
		if let Some(engine) = engine {
			engine.set_lock(id, on);
		}
	}

	/// A new audio device (PLAN §11, Q89): put the track back into the player where the model
	/// says it is. The model is left alone — its track, its scan, its position — because nothing
	/// about the file changed, only where it plays; and nothing is started, because the device
	/// went away with the players paused.
	pub fn reopened(&self, id: DeckId, engine: &Option<Engine>) -> Option<String> {
		let (Some(engine), Some(track)) = (engine, &self.track) else {
			return None;
		};
		engine
			.load(id, &track.path)
			.and_then(|_| engine.seek(id, self.position, &track.path))
			.inspect(|()| {
				if let Some(looping) = self.looping {
					engine.go_round(id, &track.path, looping);
				}
			})
			.err()
			.map(|error| format!("{}: {error:#}", id.label()))
	}

	/// The file ran out (PLAN §7): put it back in the player, and stop at the top of it.
	///
	/// `empty()` going true means rodio has *consumed* the source and dropped it, so there is
	/// nothing left in the player to start. The app is about to show that track stopped at 0:00
	/// with a live Play button, and that button would be a lie — `play()` on an empty player is
	/// silence.
	///
	/// `ponytail:` this re-opens the file even when a handover replaces it a moment later, which
	/// costs one header parse and one `clear()` per track. Cheap, and it is the one place where
	/// the model and rodio can disagree — worth splitting only if a handover ever feels like it
	/// hitches.
	pub fn ended(&mut self, id: DeckId, engine: &Option<Engine>) -> Option<String> {
		let reload = match (engine, &self.track) {
			(Some(engine), Some(track)) => engine
				.load(id, &track.path)
				.err()
				.map(|error| format!("{}: {error:#}", id.label())),
			_ => None,
		};

		// The reload's failure is reported over the move's, because the move cannot fail: what
		// went wrong is the file, and that is the more useful of the two things to say.
		reload.or(self.moved(id, Event::Ended, engine))
	}

	/// Put a track the device has just accepted into the model: stopped at the top, and marked
	/// as scanning, since the caller starts its scan alongside (PLAN §7, §14a). The engine is
	/// the caller's to ask first, because a file it refuses must leave the loaded track alone,
	/// and only the caller has a notice to say so.
	///
	/// The peaks are cleared now rather than when the new scan lands, so the strip never shows
	/// the outgoing track's shape under the incoming track's playhead. The tempo and the key
	/// are unknown until the same moment: the rate slider's readout shows its percentage alone.
	pub fn loaded(&mut self, path: PathBuf, duration: Option<Duration>) {
		self.transport = transition(self.transport, Event::Loaded);
		self.position = Duration::ZERO;
		self.peaks = Vec::new();
		self.rhythm = Rhythm::default();
		self.looping = None;
		self.scanning = true;
		self.track = Some(Track {
			name: crate::fsio::name_of(&path),
			path,
			duration,
			tempo: None,
			key: None,
		});
	}

	/// Take what a track's own scan found (PLAN §14a, §14e): the strip's shape, and the tempo
	/// and key the rate slider's readout wants — the loaded track's own, where the panes want a
	/// row's. Returns the notice for a scan that failed.
	///
	/// A scan takes a moment, and a player can be given a second track inside it. A result for
	/// any track but the loaded one is dropped, or it would draw the previous track under this
	/// one's playhead — and `scanning` is left alone then, because the *newer* scan is still
	/// running. A failure is odd but reachable: playback opened the file and the scan did not,
	/// because it was replaced or unmounted between the two reads.
	pub fn scanned(
		&mut self,
		id: DeckId,
		path: &Path,
		result: Result<Scan, String>,
	) -> Option<String> {
		let track = self.track.as_mut().filter(|track| track.path == path)?;
		self.scanning = false;
		match result {
			Ok(scan) => {
				self.peaks = scan.peaks;
				self.rhythm = scan.rhythm;
				track.tempo = scan.tempo;
				track.key = scan.key;
				None
			}
			Err(error) => Some(format!("{}: {error}", id.label())),
		}
	}

	/// Take the track out of the player: back to `Empty`, as if nothing had ever been
	/// loaded — except the fader and the rate slider, which are settings rather than track
	/// state, and survive the way they survive a load.
	///
	/// `scanning` goes too, deliberately: `scanned` drops a result for a track that is no
	/// longer loaded, so a scan still running for the unloaded track would otherwise leave
	/// the strip animating forever.
	///
	/// No return, unlike `moved`: dropping a source is the one thing a device cannot
	/// refuse.
	pub fn unloaded(&mut self, id: DeckId, engine: &Option<Engine>) {
		if let Some(engine) = engine {
			engine.clear(id);
		}
		self.transport = Transport::Empty;
		self.track = None;
		self.position = Duration::ZERO;
		self.peaks = Vec::new();
		self.rhythm = Rhythm::default();
		self.looping = None;
		self.scanning = false;
	}
}

/// Which player a file lands on when the gesture carries no aim — an OS drop (PLAN §10),
/// and a double-click in the files pane, which has the same "I did not say where"
/// quality.
///
/// Derived from state, so there is no armed flag to hold and nothing to get out of sync
/// with what the user sees. Rule 2 is the one that matters: it never cuts off audible
/// playback while an idle player exists.
///
/// `ponytail:` both playing means Player 1 loses its track. Arbitrary, but the hover ring
/// says which before the release, so it is shown rather than surprising. Any other
/// tie-break is one line and one test away.
pub fn idle_target(deck1: &Deck, deck2: &Deck) -> DeckId {
	if !deck1.transport.has_track() {
		DeckId::One
	} else if !deck2.transport.has_track() {
		DeckId::Two
	} else if !deck1.is_playing() {
		DeckId::One
	} else if !deck2.is_playing() {
		DeckId::Two
	} else {
		DeckId::One
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// A deck in a given transport state, with a track whenever the state implies one.
	fn deck(transport: Transport) -> Deck {
		Deck {
			transport,
			track: transport.has_track().then(|| Track {
				path: PathBuf::from("/music/track.mp3"),
				name: "track.mp3".to_string(),
				duration: None,
				tempo: None,
				key: None,
			}),
			..Default::default()
		}
	}

	/// No audio device in the room, which is what the `Option` is for — and a real state the
	/// app runs in when an interface is unplugged (PLAN §11).
	const SILENT: Option<Engine> = None;

	#[test]
	fn unloading_empties_everything_but_the_fader() {
		// Arrange: a playing player mid-track, mid-scan, fader ridden down — and no device
		// (Q48), so what is checked is the model.
		let mut player = deck(Transport::Playing);
		player.position = Duration::from_secs(90);
		player.peaks = vec![0.5];
		player.scanning = true;
		player.fader = 0.3;
		player.rate = 1.5;

		// Act
		player.unloaded(DeckId::One, &SILENT);

		// Assert: the empty state, except the fader and the rate — settings, not track state.
		// `scanning` must go with the track: the `Scanned` guard drops a result for a track
		// no longer loaded, so nothing else would ever stop the animation.
		assert_eq!(player.transport, Transport::Empty);
		assert!(player.track.is_none());
		assert_eq!(player.position, Duration::ZERO);
		assert!(player.peaks.is_empty());
		assert!(!player.scanning);
		assert_eq!(
			player.fader, 0.3,
			"the fader is the mixer's, not the track's"
		);
		assert_eq!(player.rate, 1.5, "and the rate slider is a fader too");
	}

	#[test]
	fn the_rate_slider_is_remembered_with_or_without_a_device() {
		// Arrange: a playing player and nothing plugged in (Q48) — what is checkable is the
		// model, and the model is the slider's position.
		let mut player = deck(Transport::Playing);

		// Act / Assert: the slider lands where it was put, and the floor is still a rate the
		// model remembers — pulling it back up is the rest of the same gesture, so the
		// position must not snap elsewhere while the device sits paused.
		player.rated(DeckId::One, 1.5, &SILENT);
		assert_eq!(player.rate, 1.5);
		player.rated(DeckId::One, 0.0, &SILENT);
		assert_eq!(player.rate, 0.0);
		assert_eq!(
			player.transport,
			Transport::Playing,
			"the slider's 0% is a pause in the device, not a transport event"
		);
	}

	#[test]
	fn a_seek_leaves_the_transport_alone_unless_it_was_at_the_top() {
		// Arrange / Act / Assert: Q14's rule — moving the playhead is not a transport gesture,
		// so a playing player carries on and a paused one stays paused.
		assert_eq!(
			transition(Transport::Playing, Event::Seeked),
			Transport::Playing
		);
		assert_eq!(
			transition(Transport::Paused, Event::Seeked),
			Transport::Paused
		);

		// Except from Stopped, which in this app means *at the top of the track*: a player
		// labelled "stopped" sitting at 1:30 is the label lying about where Play would start.
		assert_eq!(
			transition(Transport::Stopped, Event::Seeked),
			Transport::Paused
		);
	}

	#[test]
	fn moving_the_transport_moves_the_model_with_no_device_at_all() {
		// Arrange: a playing player and nothing plugged in (Q48).
		let mut player = deck(Transport::Playing);
		player.position = Duration::from_secs(90);

		// Act / Assert: Pause is the state and nothing else — the playhead stays where the
		// listener last heard it, which is what makes Play a resume.
		assert_eq!(player.moved(DeckId::One, Event::Pause, &SILENT), None);
		assert_eq!(player.transport, Transport::Paused);
		assert_eq!(player.position, Duration::from_secs(90), "paused in place");

		// Stop is a rewind, and it says so in the model rather than waiting for the tick —
		// which does not run while nothing is playing.
		assert_eq!(player.moved(DeckId::One, Event::Stop, &SILENT), None);
		assert_eq!(player.transport, Transport::Stopped);
		assert_eq!(player.position, Duration::ZERO);
	}

	#[test]
	fn both_ends_of_a_track_land_at_the_top_of_it() {
		// Arrange: a playing track about to run out.
		let mut player = deck(Transport::Playing);
		player.position = Duration::from_secs(215);

		// Act / Assert: the file running out and the Stop button agree about where the player
		// ends up. They were zeroing the playhead in three separate places before Q48, and one
		// of the three did not.
		assert_eq!(player.ended(DeckId::One, &SILENT), None);
		assert_eq!(player.transport, Transport::Stopped);
		assert_eq!(player.position, Duration::ZERO);
	}

	#[test]
	fn a_seek_on_a_stopped_player_moves_the_playhead_and_the_label_together() {
		// Arrange: a stopped player, which means one sitting at the top of its track.
		let mut player = deck(Transport::Stopped);

		// Act
		assert_eq!(
			player.seek(DeckId::One, Duration::from_secs(90), &SILENT),
			None
		);

		// Assert: both, or the readout and the label disagree about the same player — the
		// playhead is set here rather than left to the tick, which does not run for a player
		// that is not playing.
		assert_eq!(player.position, Duration::from_secs(90));
		assert_eq!(player.transport, Transport::Paused);
	}

	/// Four beats at 120 from ten seconds in: ten to twelve.
	const BAR: Loop = Loop {
		start: Duration::from_secs(10),
		beat: Duration::from_millis(500),
		beats: 4.0,
	};

	#[test]
	fn a_seek_out_of_a_loop_ends_it_and_one_inside_does_not() {
		// Arrange
		let mut player = deck(Transport::Playing);
		assert_eq!(player.go_round(DeckId::One, BAR, &SILENT), None);

		// Act / Assert: the start is in it and the end is not, being the start again.
		for (to, stays) in [(10_000, true), (11_999, true), (12_000, false)] {
			player.looping = Some(BAR);
			player.seek(DeckId::One, Duration::from_millis(to), &SILENT);
			assert_eq!(player.looping.is_some(), stays, "a seek to {to} ms");
		}

		// Everything that goes to the top of a track, or takes it out, ends it too.
		player.looping = Some(BAR);
		player.moved(DeckId::One, Event::Stop, &SILENT);
		assert_eq!(player.looping, None, "Stop");
		player.looping = Some(BAR);
		player.moved(DeckId::One, Event::Pause, &SILENT);
		assert_eq!(player.looping, Some(BAR), "Pause is not a way out");
		player.loaded(PathBuf::from("/music/next.mp3"), None);
		assert_eq!(player.looping, None, "a load");
		player.looping = Some(BAR);
		player.unloaded(DeckId::One, &SILENT);
		assert_eq!(player.looping, None, "an unload");
	}

	#[test]
	fn a_loop_past_the_end_of_the_track_is_refused_and_changes_nothing() {
		// Arrange: a track of fifteen seconds, going round ten to twelve.
		let mut player = deck(Transport::Playing);
		player.track.as_mut().expect("a track").duration = Some(Duration::from_secs(15));
		player.go_round(DeckId::One, BAR, &SILENT);

		// Act: doubled to fourteen, which fits, and again to eighteen, which does not.
		let fits = player.go_round(DeckId::One, Loop { beats: 8.0, ..BAR }, &SILENT);
		let past = player.go_round(DeckId::One, Loop { beats: 16.0, ..BAR }, &SILENT);

		// Assert: said, and still going round the eight.
		assert_eq!(fits, None);
		assert!(past.is_some_and(|notice| notice.contains("Loop 16")));
		assert_eq!(player.looping, Some(Loop { beats: 8.0, ..BAR }));
		assert_eq!(player.loop_beats, 8.0);
	}

	#[test]
	fn a_loop_moves_by_a_beat_either_way_and_not_before_the_start() {
		// Arrange / Act / Assert
		let start = |looping: Option<Loop>| looping.map(|looping| looping.start.as_millis());
		assert_eq!(start(BAR.moved(true)), Some(10_500));
		assert_eq!(start(BAR.moved(false)), Some(9_500));
		assert_eq!(BAR.moved(true).and_then(|on| on.moved(false)), Some(BAR));

		let first = Loop {
			start: Duration::from_millis(300),
			..BAR
		};
		assert_eq!(first.moved(false), None, "0.2 s before the track");
	}

	#[test]
	fn a_loop_halves_down_to_a_thirty_second_of_a_beat() {
		// Act: every size there is, from the longest down.
		let sizes: Vec<f64> = std::iter::successors(Some(Loop::LONGEST), |beats| Some(beats / 2.0))
			.take_while(|beats| *beats >= Loop::SHORTEST)
			.collect();

		// Assert: named as the button names them, and as long as they say.
		let names: Vec<String> = sizes.iter().copied().map(Loop::size).collect();
		assert_eq!(names.join(" "), "32 16 8 4 2 1 1/2 1/4 1/8 1/16 1/32");
		let length = |beats| Loop { beats, ..BAR }.length();
		assert_eq!(length(32.0), Duration::from_secs(16));
		assert_eq!(length(Loop::SHORTEST), Duration::from_micros(15_625));
	}

	#[test]
	fn a_place_outside_a_loop_has_its_beat_inside() {
		// Arrange / Act / Assert: a tenth of a second before the start is a tenth before the end,
		// one past the end is that far past the start, and one inside stays.
		for (at, inside) in [(9_900, 11_900), (12_300, 10_300), (11_000, 11_000)] {
			let around = BAR.around(Duration::from_millis(at));
			let expected = Duration::from_millis(inside);
			assert!(around.abs_diff(expected) < Duration::from_micros(1), "{at}");
		}
	}

	#[test]
	fn an_empty_player_cannot_be_moved_by_anything() {
		// Arrange: no track, which is every button drawn dead — but the model must not depend
		// on the view having remembered that.
		let mut player = deck(Transport::Empty);

		// Act / Assert
		for event in [Event::Play, Event::Pause, Event::Stop, Event::Ended] {
			assert_eq!(player.moved(DeckId::One, event, &SILENT), None);
			assert_eq!(player.transport, Transport::Empty, "{event:?}");
		}

		// A seek is the one that could have slipped through, because its own rule is about
		// `Stopped` and an empty player is not that — and it moves the playhead before it looks
		// at the transport at all, so an empty player would have shown 0:09 on its readout.
		assert_eq!(
			player.seek(DeckId::Two, Duration::from_secs(9), &SILENT),
			None
		);
		assert_eq!(player.transport, Transport::Empty);
		assert_eq!(player.position, Duration::ZERO, "nowhere to seek to");
	}

	#[test]
	fn loading_always_lands_on_stopped() {
		// Arrange / Act / Assert: from every state, including over a playing track —
		// load replaces, and the replacement is paused at 0 (PLAN §7).
		for state in [
			Transport::Empty,
			Transport::Stopped,
			Transport::Playing,
			Transport::Paused,
		] {
			assert_eq!(
				transition(state, Event::Loaded),
				Transport::Stopped,
				"loading over {state:?}"
			);
		}
	}

	/// What a scan of `/music/next.mp3` finds: a shape, a tempo, no key.
	fn found() -> Result<Scan, String> {
		Ok(Scan {
			peaks: vec![0.25, 0.75],
			trim: None,
			tempo: Some(128.0),
			key: None,
			rhythm: Rhythm {
				envelope: vec![9, 99],
				downbeat: Some(Duration::from_millis(40)),
			},
		})
	}

	#[test]
	fn a_load_clears_the_outgoing_shape_and_starts_a_scan() {
		// Arrange: a playing player, mid-track, its strip drawn.
		let mut player = deck(Transport::Playing);
		player.position = Duration::from_secs(90);
		player.peaks = vec![0.5];
		player.rhythm.envelope = vec![200];

		// Act
		player.loaded(
			PathBuf::from("/music/next.mp3"),
			Some(Duration::from_secs(200)),
		);

		// Assert: stopped at the top, no shape until its own scan lands, and that scan running.
		assert_eq!(player.transport, Transport::Stopped);
		assert_eq!(player.position, Duration::ZERO);
		assert!(player.peaks.is_empty());
		assert_eq!(player.rhythm, Rhythm::default(), "the band forgets it too");
		assert!(player.scanning);
		let track = player.track.expect("a track after a load");
		assert_eq!(track.name, "next.mp3");
		assert_eq!(track.duration, Some(Duration::from_secs(200)));
	}

	#[test]
	fn a_scan_for_the_loaded_track_fills_the_strip_and_the_readout() {
		// Arrange
		let mut player = Deck::default();
		player.loaded(PathBuf::from("/music/next.mp3"), None);

		// Act
		let notice = player.scanned(DeckId::One, Path::new("/music/next.mp3"), found());

		// Assert
		assert_eq!(notice, None);
		assert!(!player.scanning);
		assert_eq!(player.peaks, vec![0.25, 0.75]);
		assert_eq!(player.rhythm.envelope, vec![9, 99], "and the band");
		assert_eq!(player.track.and_then(|track| track.tempo), Some(128.0));
	}

	#[test]
	fn a_scan_for_a_replaced_track_is_dropped_and_the_newer_one_keeps_running() {
		// Arrange: the first track's scan is still out when a second track is loaded.
		let mut player = Deck::default();
		player.loaded(PathBuf::from("/music/first.mp3"), None);
		player.loaded(PathBuf::from("/music/next.mp3"), None);

		// Act: the first track's scan lands, and fails, which says nothing either.
		let shape = player.scanned(DeckId::One, Path::new("/music/first.mp3"), found());
		let failure = player.scanned(
			DeckId::One,
			Path::new("/music/first.mp3"),
			Err("gone".into()),
		);

		// Assert: no shape, no notice, and the strip still animating for the second scan.
		assert_eq!((shape, failure), (None, None));
		assert!(player.peaks.is_empty());
		assert!(player.scanning);
	}

	#[test]
	fn a_failed_scan_of_the_loaded_track_stops_the_sweep_and_says_so() {
		// Arrange
		let mut player = Deck::default();
		player.loaded(PathBuf::from("/music/next.mp3"), None);

		// Act
		let notice = player.scanned(
			DeckId::Two,
			Path::new("/music/next.mp3"),
			Err("gone".into()),
		);

		// Assert
		assert_eq!(notice, Some("Player 2: gone".to_string()));
		assert!(!player.scanning);
	}

	#[test]
	fn an_empty_player_ignores_every_transport_event() {
		// Arrange / Act / Assert: the buttons are drawn disabled, but the state machine
		// must not depend on the view having remembered to do that.
		for event in [
			Event::Play,
			Event::Pause,
			Event::Stop,
			Event::Ended,
			Event::Seeked,
		] {
			assert_eq!(
				transition(Transport::Empty, event),
				Transport::Empty,
				"{event:?} on an empty player"
			);
		}
	}

	#[test]
	fn play_pause_and_stop_walk_the_three_states() {
		// Arrange / Act / Assert: the loop in PLAN §7's diagram, edge by edge.
		assert_eq!(
			transition(Transport::Stopped, Event::Play),
			Transport::Playing
		);
		assert_eq!(
			transition(Transport::Playing, Event::Pause),
			Transport::Paused
		);
		assert_eq!(
			transition(Transport::Paused, Event::Play),
			Transport::Playing
		);
		assert_eq!(
			transition(Transport::Playing, Event::Stop),
			Transport::Stopped
		);
		assert_eq!(
			transition(Transport::Paused, Event::Stop),
			Transport::Stopped
		);
	}

	#[test]
	fn an_event_for_a_state_already_moved_past_changes_nothing() {
		// Arrange / Act / Assert: a tick can report `empty()` on a player the user has
		// just stopped, and Pause can arrive for a player that is not playing. Neither
		// is an error; both are no-ops.
		assert_eq!(
			transition(Transport::Stopped, Event::Ended),
			Transport::Stopped
		);
		assert_eq!(
			transition(Transport::Paused, Event::Ended),
			Transport::Paused
		);
		assert_eq!(
			transition(Transport::Stopped, Event::Pause),
			Transport::Stopped
		);
		assert_eq!(
			transition(Transport::Paused, Event::Pause),
			Transport::Paused
		);
	}

	#[test]
	fn an_unaimed_load_prefers_an_empty_player_then_an_idle_one() {
		// Arrange / Act / Assert: the table from PLAN §12, case for case.
		let empty = || deck(Transport::Empty);
		let stopped = || deck(Transport::Stopped);
		let playing = || deck(Transport::Playing);
		let paused = || deck(Transport::Paused);

		assert_eq!(idle_target(&empty(), &empty()), DeckId::One, "both empty");
		assert_eq!(
			idle_target(&stopped(), &empty()),
			DeckId::Two,
			"one loaded, two empty"
		);
		assert_eq!(
			idle_target(&empty(), &stopped()),
			DeckId::One,
			"one empty, two loaded"
		);
		assert_eq!(
			idle_target(&playing(), &paused()),
			DeckId::Two,
			"never interrupt the playing one"
		);
		assert_eq!(
			idle_target(&paused(), &playing()),
			DeckId::One,
			"never interrupt the playing one, mirrored"
		);
		assert_eq!(
			idle_target(&playing(), &playing()),
			DeckId::One,
			"both playing — arbitrary but total"
		);
	}

	#[test]
	fn an_unaimed_load_never_names_a_playing_player_while_an_idle_one_exists() {
		// Arrange: every pairing of the four states.
		let states = [
			Transport::Empty,
			Transport::Stopped,
			Transport::Playing,
			Transport::Paused,
		];

		for first in states {
			for second in states {
				let (deck1, deck2) = (deck(first), deck(second));

				// Act
				let target = idle_target(&deck1, &deck2);
				let chosen = match target {
					DeckId::One => &deck1,
					DeckId::Two => &deck2,
				};

				// Assert: the invariant, not the table — this is what rule 2 is for.
				if chosen.is_playing() {
					assert!(
						deck1.is_playing() && deck2.is_playing(),
						"{first:?} + {second:?} chose a playing player with an idle one available"
					);
				}
			}
		}
	}
}
