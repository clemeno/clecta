//! The plumbing between the decoder and the player (PLAN §7c): the rate a player runs at —
//! with the pitch, or without it — and where in the *file* its playhead really is.
//!
//! Every source is wrapped in a `Stretched` on its way into the player, and the rate happens
//! *here*, not in rodio's speed stage, which stays at 1.0 for the life of the app. rodio
//! implements speed as a lie about the source's sample rate, and the resampler behind the mixer
//! only re-reads a source's rate when its span runs out — so a source that reports one long
//! span, which this one is (constant rate, constant channels, first sample to last), keeps
//! whatever factor it was appended with for ever and the slider does nothing at all. Reporting
//! fake span boundaries to make rodio look again would buy varispeed at the price of the
//! resampler being thrown away and rebuilt at every boundary, losing the frames it had read
//! ahead each time: a periodic click, and a playhead drifting from what is heard. Doing the
//! rate here costs an interpolation instead, and leaves one place where the tempo happens.
//!
//! The playhead is the other half of the same reason. rodio counts the *output*, which under
//! any rate at all is a different number of samples from the input it was made of — so the
//! wrapper counts the input side itself: interleaved source samples, the file's own timeline,
//! whatever the rate. One writer on the audio thread, readers on the GUI thread, no locks.
//!
//! The lock's stretch is WSOLA — waveform-similarity overlap-add, the standard way to move tempo
//! and leave pitch alone. Output is synthesized a half-window at a time: each block takes a
//! window of input from wherever the rate says the playhead should be, *searches* a little
//! neighbourhood for the offset that lines its waveform up with the end of the previous
//! block, and crossfades the two. The search is what separates it from plain overlap-add,
//! whose misaligned joins phase audibly on anything tonal.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rodio::source::SeekError;
use rodio::{ChannelCount, Sample, SampleRate, Source};

/// How many samples the wrapper counts locally before it tells `Shared`. An atomic write per
/// sample would put a synchronised operation in the hottest loop in the app; a batch of 1024
/// is ~12 ms of a stereo file, well under the 50 ms tick that reads it.
const FLUSH: u32 = 1024;

/// Half a stretch window, in frames — the synthesis hop: every block emits this many frames
/// and crossfades over all of them. 1024 frames is ~23 ms at 44.1 kHz, inside the 20–40 ms
/// band where WSOLA neither smears transients (windows too long) nor warbles (too short).
const OVERLAP: usize = 1024;

/// One whole analysis window: the crossfaded half and the half that becomes the next tail.
const WINDOW: usize = 2 * OVERLAP;

/// How many frames of neighbourhood the alignment search sweeps, forward from the ideal
/// position. ~6 ms — enough to find the same phase of anything down to a bass note's period.
const SEARCH: usize = 256;

/// The correlation reads every fourth frame of the first channel. `ponytail:` a 16× cheaper
/// search that is a little worse at aligning the very highest frequencies; full-rate,
/// all-channel correlation is the upgrade if the lock ever sounds rough on hats.
const CORRELATION_STEP: usize = 4;

/// How far from 1.0 the rate has to be before the wrapper re-times anything: re-reading a
/// track at exactly its own speed would cost CPU to make it very slightly worse.
const ENGAGE: f32 = 0.001;

/// How quickly a record under the hand catches up with the hand (Q98), as a time constant in
/// seconds. The GUI reports the hand in steps, a mouse move at a time; following each one over
/// 15 ms turns those steps into a smooth speed, which is the pitch heard, and still keeps the
/// record within a few hundredths of a second of the hand.
const HAND: f64 = 0.015;

/// The fastest a hand can spin the record, as a multiple of its own speed (Q98). It also caps
/// how far past the decoded groove one frame can reach.
const SPIN: f64 = 4.0;

/// How quickly the level follows the record's speed under the hand (Q98), in seconds: fast
/// enough to sound like the record stopping, slow enough that the stop is not a click.
const LEVEL: f64 = 0.003;

/// How many interleaved samples the sound takes to come back after the hand lets go (Q98):
/// ~6 ms of a stereo file, from wherever the hand's level had fallen to.
const RETURN: f32 = 512.0;

/// How many interleaved samples a loop's end takes to become its start (Q101): ~6 ms of a stereo
/// file, over which what is leaving fades into what comes just before the start, so the jump is
/// not a click.
const SEAM: u64 = 512;

/// `Shared::loop_end` with no loop.
const NO_LOOP: u64 = u64::MAX;

/// A piece of the file decoded off the audio thread, on the GUI's word: around where the hand took
/// hold of a record (Q98), so that a scratch can play backwards, or from a loop's start on (Q101),
/// so that going back to it is not a seek. A decoder can do neither.
#[derive(Debug)]
pub struct Groove {
	/// The frame of the file its first sample is.
	pub start: u64,
	/// Interleaved samples from there on.
	pub samples: Vec<f32>,
}

/// The way a groove goes from the thread that decodes it to the audio thread, which cannot wait for
/// it (PLAN Q107): empty until one lands, and closed to one that is not wanted any more.
#[derive(Debug, Default)]
pub struct Lent {
	/// How many times what was wanted has stopped being so.
	given_up: AtomicU32,
	groove: Mutex<Option<Arc<Groove>>>,
}

impl Lent {
	/// What a groove asked for now has to land with.
	pub fn ticket(&self) -> u32 {
		self.given_up.load(Ordering::Relaxed)
	}

	/// A groove, decoded: dropped if it was given up while that took place.
	pub fn land(&self, ticket: u32, groove: Groove) {
		if let Ok(mut slot) = self.groove.lock()
			&& ticket == self.ticket()
		{
			*slot = Some(Arc::new(groove));
		}
	}

	/// Nothing asked for so far is wanted any more, landed or on its way. Counted with the lock
	/// held: a groove landing between the two would pass for one still wanted.
	fn give_up(&self) {
		if let Ok(mut slot) = self.groove.lock() {
			self.given_up.fetch_add(1, Ordering::Relaxed);
			*slot = None;
		}
	}

	/// What has landed, for the audio thread, which only ever `try_lock`s: a GUI thread in the
	/// middle of one of the above costs it a frame of waiting, never a block.
	fn landed(&self) -> Option<Arc<Groove>> {
		self.groove.try_lock().ok()?.clone()
	}
}

/// One player's rate plumbing, shared between the GUI thread and the audio thread.
///
/// Lives on the `Engine`, one per player, and **survives every load**: the slider and the
/// lock are physical switches, so a new track plays at whatever they already say — the
/// wrapper around each loaded source holds a clone and writes the playhead, the engine
/// reads it.
#[derive(Debug)]
pub struct Shared {
	/// The playhead, in interleaved source samples — the file's own timeline, whatever the
	/// player's speed, which is what keeps the readout and the strip truthful at 150%.
	position: AtomicU64,
	/// The rate as `f32` bits: 1.0 is the track's own speed, 0.5 half, 2.0 double.
	rate: AtomicU32,
	/// The key lock (MT/KL): the rate moves the tempo alone, and the pitch stays put.
	lock: AtomicBool,
	/// Interleaved samples per second of the loaded file — sample rate × channels. Written
	/// at load, read to turn `position` into a `Duration`.
	per_second: AtomicU32,
	/// And its channels, so that a time becomes a whole number of frames.
	channels: AtomicU32,
	/// A hand has the record (Q98): the wrapper plays what the hand does with it, from the
	/// groove, and leaves the decoder where it was.
	hand: AtomicBool,
	/// Where the hand has moved the record since it took hold, in the file's seconds, as `f64`
	/// bits. Written by the rhythm band on every move.
	moved: AtomicU64,
	/// What the hand plays from, given up when another source comes. Not when the hand comes back:
	/// what it had is around the same place, and there to play from until the next lands.
	pub(super) groove: Lent,
	/// How far the decoder has got, in interleaved samples: where a loop is let out into, however
	/// far back it has been moved since (Q102).
	decoded: AtomicU64,
	/// The loop's two ends (Q101), in interleaved samples of the file.
	loop_start: AtomicU64,
	loop_end: AtomicU64,
	/// The audio of the loop, from a little before its start on, given up with the loop. Until it
	/// has landed, the track plays on past the loop's end.
	pub(super) round: Lent,
}

impl Default for Shared {
	fn default() -> Self {
		Self {
			position: AtomicU64::new(0),
			rate: AtomicU32::new(1.0_f32.to_bits()),
			lock: AtomicBool::new(false),
			per_second: AtomicU32::new(0),
			channels: AtomicU32::new(1),
			hand: AtomicBool::new(false),
			moved: AtomicU64::new(0.0_f64.to_bits()),
			groove: Lent::default(),
			decoded: AtomicU64::new(0),
			loop_start: AtomicU64::new(0),
			loop_end: AtomicU64::new(NO_LOOP),
			round: Lent::default(),
		}
	}
}

impl Shared {
	pub fn rate(&self) -> f32 {
		f32::from_bits(self.rate.load(Ordering::Relaxed))
	}

	pub(super) fn set_rate(&self, rate: f32) {
		self.rate.store(rate.to_bits(), Ordering::Relaxed);
	}

	pub fn locked(&self) -> bool {
		self.lock.load(Ordering::Relaxed)
	}

	pub(super) fn set_lock(&self, on: bool) {
		self.lock.store(on, Ordering::Relaxed);
	}

	/// What the wrapper should be doing to the stream right now: nothing, varispeed, or the
	/// lock's stretch. Read per sample, so both switches take effect within one sample.
	fn mode(&self) -> Mode {
		if (self.rate() - 1.0).abs() <= ENGAGE {
			Mode::Through
		} else if self.locked() {
			Mode::Wsola
		} else {
			Mode::Vari
		}
	}

	/// The playhead, in the file's own seconds.
	pub fn position(&self) -> Duration {
		self.time(self.position.load(Ordering::Relaxed))
	}

	/// How far into the file the decoder has got.
	pub(super) fn decoded(&self) -> Duration {
		self.time(self.decoded.load(Ordering::Relaxed))
	}

	/// A count of interleaved samples as a place in the file.
	fn time(&self, samples: u64) -> Duration {
		let per_second = self.per_second.load(Ordering::Relaxed);
		if per_second == 0 {
			return Duration::ZERO;
		}
		Duration::from_secs_f64(samples as f64 / f64::from(per_second))
	}

	/// A new source: remember its format, and put the playhead back at the top. The rate and
	/// the lock are deliberately left alone — switches stay where they were put. The hand and
	/// its groove are not, nor is the loop: they were on the last record.
	fn loaded(&self, rate: u32, channels: u16) {
		self.per_second
			.store(rate.saturating_mul(u32::from(channels)), Ordering::Relaxed);
		self.channels
			.store(u32::from(channels).max(1), Ordering::Relaxed);
		self.position.store(0, Ordering::Relaxed);
		self.decoded.store(0, Ordering::Relaxed);
		self.go_straight();
		self.hand.store(false, Ordering::Relaxed);
		self.groove.give_up();
	}

	/// A hand takes hold of the record (Q98), not having moved it yet.
	pub(super) fn grab(&self) {
		self.moved.store(0.0_f64.to_bits(), Ordering::Relaxed);
		self.hand.store(true, Ordering::Relaxed);
	}

	/// The hand has moved the record this far from where it took hold, in the file's seconds.
	pub fn move_hand(&self, seconds: f64) {
		self.moved.store(seconds.to_bits(), Ordering::Relaxed);
	}

	/// The hand lets go, and the record plays on (Q98).
	pub(super) fn let_go(&self) {
		self.hand.store(false, Ordering::Relaxed);
	}

	/// Go round from `start` to `end` (Q101), once the audio from there has landed in `round`: until
	/// then the track plays on, and joins the loop at the place it would have reached.
	pub(super) fn go_round(&self, start: Duration, end: Duration) {
		self.go_straight();
		self.loop_start
			.store(self.samples(start), Ordering::Relaxed);
		self.loop_end.store(self.samples(end), Ordering::Relaxed);
	}

	/// No loop, or no longer: the round under way is the last, and the track plays on out of it.
	pub(super) fn go_straight(&self) {
		self.loop_end.store(NO_LOOP, Ordering::Relaxed);
		self.round.give_up();
	}

	/// Whether there is a loop, its audio there or not.
	pub(super) fn goes_round(&self) -> bool {
		self.loop_end.load(Ordering::Relaxed) != NO_LOOP
	}

	/// How far into the file a loop's audio reaches, once it has landed, for a test to wait on.
	#[cfg(test)]
	pub(super) fn round_end(&self) -> Option<Duration> {
		let round = self.round.landed()?;
		let channels = u64::from(self.channels.load(Ordering::Relaxed));
		Some(self.time(round.start * channels + round.samples.len() as u64))
	}

	/// A place in the file as a count of interleaved samples, on a whole frame.
	fn samples(&self, at: Duration) -> u64 {
		let channels = u64::from(self.channels.load(Ordering::Relaxed));
		let per_second = f64::from(self.per_second.load(Ordering::Relaxed));
		(at.as_secs_f64() * per_second / channels as f64).round() as u64 * channels
	}
}

/// Which of the three things the wrapper is doing to the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
	/// The rate is 1.0: every sample is handed over exactly as it arrived. The overwhelmingly
	/// common case, and it costs a load and a compare per sample.
	Through,
	/// Varispeed: the input is read at `rate` frames per output frame, so the pitch goes with
	/// the tempo — a record pushed faster, which is what the lock being *off* means.
	Vari,
	/// The key lock: the same tempo change, with the pitch left where it was.
	Wsola,
}

/// The source a player is actually given: the decoder, counted — and re-timed, at whatever
/// rate the slider says, with or without the pitch coming along.
///
/// Three modes, decided per sample from `Shared` (see `Mode`). Both re-timing modes share all
/// the bookkeeping below — the input buffer, the anchor, the output queue — and differ only in
/// how they turn `OVERLAP` frames of output out of `OVERLAP × rate` frames of input: `Vari`
/// interpolates, `Wsola` searches and crossfades. The playhead advances by the *input* frames
/// consumed, written as each block's anchor, so the readout moves in ~23 ms steps under a
/// 50 ms tick and always means a place in the file.
///
/// `ponytail:` a mode switch mid-play joins bluntly — up to one synthesized block is
/// dropped, and a stale half-window of buffered input can replay — a one-time click bounded
/// by ~50 ms, against buffering logic that would otherwise have to splice two timelines.
pub struct Stretched<S> {
	inner: S,
	shared: Arc<Shared>,
	/// Where in the file the next sample read comes from, in interleaved samples, and where the
	/// decoder stands. The same place, except inside a loop (Q101): there the decoder waits at
	/// the furthest it has been, and what comes before that is read from `round`.
	fed: u64,
	read: u64,
	round: Option<Arc<Groove>>,
	/// The last time round: where it landed, and how far back that was.
	turned: (u64, u64),
	/// Interleaved samples per frame, fixed at load like the rate is (see `audio::scan`'s
	/// note on spans).
	channels: usize,
	/// Pass-through: samples counted since the last flush to `shared`.
	pending: u32,
	/// Which mode the last sample was produced in, so a switch is noticed once.
	mode: Mode,
	/// Re-timing: synthesized output waiting to be handed over.
	out: VecDeque<f32>,
	/// Re-timing: buffered input, interleaved, starting at frame `buffer_start`.
	buffer: VecDeque<f32>,
	buffer_start: u64,
	/// The stretch alone: the previous block's second half — what the next block aligns to.
	tail: Vec<f32>,
	/// Re-timing: where the next block's window starts, in input frames. Advances by
	/// `OVERLAP × rate` per block, which is the whole tempo change, in either mode.
	next_input: f64,
	/// The stretch alone: the first block passes through unfaded, there being no tail yet.
	primed: bool,
	/// The record under a hand (Q98), while it is.
	scratch: Option<Scratch>,
	/// The level the sound is coming back at after the hand let go, 1.0 once it is back.
	level: f32,
}

/// A record under the hand (Q98): where it was taken hold of, where it is now, and what is
/// coming out — one frame at a time, handed over a sample at a time.
struct Scratch {
	/// Where the hand took hold, in frames: what the listener was hearing then.
	anchor: f64,
	/// The playhead as it was published then, given back when the hand lets go without a seek,
	/// since the decoder has not moved.
	resumed: u64,
	/// Where the record is now, in frames, and how loud it sounds there.
	at: f64,
	level: f32,
	/// The two smoothing steps, per frame at this file's rate.
	follow: f64,
	fade: f32,
	groove: Option<Arc<Groove>>,
	/// The frame being handed over, and which of its samples is next.
	frame: Vec<f32>,
	channel: usize,
	/// Frames since the groove and the playhead were last looked at.
	count: u32,
}

impl<S: Source> Stretched<S> {
	pub fn new(inner: S, shared: Arc<Shared>) -> Self {
		shared.loaded(inner.sample_rate().get(), inner.channels().get());
		let channels = usize::from(inner.channels().get());
		Self {
			inner,
			shared,
			fed: 0,
			read: 0,
			round: None,
			turned: (0, 0),
			channels,
			pending: 0,
			mode: Mode::Through,
			out: VecDeque::new(),
			buffer: VecDeque::new(),
			buffer_start: 0,
			tail: Vec::new(),
			next_input: 0.0,
			primed: false,
			scratch: None,
			level: 1.0,
		}
	}

	/// One sample of the record under the hand (Q98). The decoder is not touched: the sound is
	/// read from the groove at wherever the hand has taken the record, forwards or backwards,
	/// interpolated between frames like the varispeed, and as loud as the record is fast —
	/// what a cartridge does, and why a record held still is silent rather than a held sample.
	/// Silent too until the groove arrives, and anywhere outside it.
	fn scratched(&mut self) -> Sample {
		let channels = self.channels;
		let rate = f64::from(self.inner.sample_rate().get());
		if self.scratch.is_none() {
			self.flush();
			let published = self.shared.position.load(Ordering::Relaxed);
			// What is being heard: the playhead, less any re-timed output still queued, which
			// stands for input the playhead has already counted.
			let queued = (self.out.len() / channels) as f64 * self.ratio();
			let anchor = (published as f64 / channels as f64 - queued).max(0.0);
			self.scratch = Some(Scratch {
				anchor,
				resumed: published,
				at: anchor,
				level: self.level,
				follow: 1.0 - (-1.0 / (rate * HAND)).exp(),
				fade: (1.0 - (-1.0 / (rate * LEVEL)).exp()) as f32,
				groove: None,
				frame: vec![0.0; channels],
				channel: 0,
				count: 0,
			});
		}
		let shared = Arc::clone(&self.shared);
		let scratch = self.scratch.as_mut().expect("just made");

		if scratch.channel == 0 {
			// The groove is looked for until it arrives, and again now and then, for a newer
			// one; the playhead is published as often as the pass-through publishes its own.
			let every = FLUSH / channels as u32;
			if scratch.groove.is_none() || scratch.count.is_multiple_of(every) {
				scratch.groove = shared.groove.landed().or(scratch.groove.take());
			}
			if scratch.count.is_multiple_of(every) {
				shared
					.position
					.store((scratch.at * channels as f64) as u64, Ordering::Relaxed);
			}
			scratch.count = scratch.count.wrapping_add(1);

			let hand = f64::from_bits(shared.moved.load(Ordering::Relaxed));
			let target = scratch.anchor + hand * rate;
			let speed = ((target - scratch.at) * scratch.follow).clamp(-SPIN, SPIN);
			scratch.at = (scratch.at + speed).max(0.0);
			let loud = (speed.abs() as f32).min(1.0);
			scratch.level += (loud - scratch.level) * scratch.fade;

			let frame = scratch.at.floor();
			let fraction = (scratch.at - frame) as f32;
			for (channel, out) in scratch.frame.iter_mut().enumerate() {
				*out = scratch.groove.as_deref().map_or(0.0, |groove| {
					let index = |frame: f64| {
						let offset = frame as i64 - groove.start as i64;
						usize::try_from(offset)
							.ok()
							.map(|offset| offset * channels + channel)
					};
					let sample = |frame: f64| {
						index(frame)
							.and_then(|index| groove.samples.get(index))
							.copied()
							.unwrap_or(0.0)
					};
					let here = sample(frame);
					here + (sample(frame + 1.0) - here) * fraction
				}) * scratch.level;
			}
		}

		let sample = scratch.frame[scratch.channel];
		scratch.channel = (scratch.channel + 1) % channels;
		sample
	}

	/// The next sample of the file, from the decoder or round the loop (Q101).
	///
	/// Every mode reads its input here, so a loop is the same thing at any rate, and what the
	/// re-timing buffers and searches runs across the jump as it runs across any other sample.
	/// Going back is reading `round` instead of the decoder, never a seek: that would be file IO on
	/// the audio thread at every turn, and a WebM without cues cannot do it at all.
	fn input(&mut self) -> Option<Sample> {
		let end = self.shared.loop_end.load(Ordering::Relaxed);
		let round = if self.fed.saturating_add(SEAM) >= end && end != NO_LOOP {
			self.shared.round.landed()
		} else {
			None
		};
		let start = self.shared.loop_start.load(Ordering::Relaxed);
		let length = end.saturating_sub(start).max(1);
		if self.fed >= end && round.is_some() {
			// The remainder, not the start: audio that arrived late joins the loop in time, and so
			// does a player whose loop was moved back from under it (Q102).
			let from = self.fed;
			self.fed = start + from.saturating_sub(start) % length;
			self.turned = (self.fed, from - self.fed);
			self.round.clone_from(&round);
		}

		let looped = if self.fed < self.read {
			self.looped(self.round.as_deref(), self.fed)
		} else {
			self.round = None;
			None
		};
		let mut sample = match looped {
			Some(sample) => sample,
			// Out of the loop at the decoder, which is where it was left — or, for a piece that
			// could not be decoded as far, a skip to it.
			None => {
				let sample = self.inner.next()?;
				self.fed = self.read;
				self.read += 1;
				sample
			}
		};

		if self.fed < end
			&& let Some(before) = self
				.fed
				.checked_sub(length)
				.and_then(|at| self.looped(round.as_deref(), at))
		{
			// At most half the loop, or a very short one (Q103) would start already half faded.
			let seam = SEAM.min(length / 2).max(1);
			let left = ((end - self.fed) as f32 / seam as f32).min(1.0);
			sample = sample * left + before * (1.0 - left);
		}
		self.fed += 1;
		Some(sample)
	}

	/// One sample of a decoded piece, by its place in the file.
	fn looped(&self, round: Option<&Groove>, at: u64) -> Option<Sample> {
		let round = round?;
		let offset = at.checked_sub(round.start * self.channels as u64)?;
		round.samples.get(offset as usize).copied()
	}

	/// Tell `Shared` where the playhead is: `ahead` samples before the next one to be read, which
	/// just after a jump back is still before the jump. Told from the jump and not from the loop's
	/// start, which is ahead of the playhead when the loop has been moved there (Q102).
	fn publish(&self, ahead: u64) {
		let mut at = self.fed.saturating_sub(ahead);
		let (landed, back) = self.turned;
		if at < landed {
			// Several times, for a loop shorter than what is waiting to be heard (Q103).
			at += (landed - at).div_ceil(back) * back;
		}
		self.shared.position.store(at, Ordering::Relaxed);
		self.shared.decoded.store(self.read, Ordering::Relaxed);
	}

	fn flush(&mut self) {
		if self.pending > 0 {
			self.publish(self.buffer.len() as u64);
			self.pending = 0;
		}
	}

	/// Point the re-timing at wherever the playhead is now: the anchor, and empty buffers.
	fn align(&mut self) {
		self.out.clear();
		self.buffer.clear();
		self.tail.clear();
		self.primed = false;
		let frame = self.shared.position.load(Ordering::Relaxed) / self.channels as u64;
		self.buffer_start = frame;
		self.next_input = frame as f64;
	}

	/// Notice a flipped lock or a rate crossing 1.0 — once, so buffers are reset once.
	fn switch(&mut self, mode: Mode) {
		let was = std::mem::replace(&mut self.mode, mode);
		match (was, mode) {
			// Into a re-timing mode: the count is settled, and the anchor starts wherever the
			// pass-through left the playhead.
			(Mode::Through, _) => {
				self.flush();
				self.align();
			}
			// Out of both: keeps `buffer` — real source samples, drained by the pass-through
			// path and counted there — but drops `out`, which is synthesized audio standing for
			// input the count has already claimed; handing it over would play that input twice.
			(_, Mode::Through) => self.out.clear(),
			// Between the two: the anchor and the buffer carry over untouched, because both
			// modes mean the same thing by them. Only the crossfade's memory is stale.
			_ => {
				self.tail.clear();
				self.primed = false;
			}
		}
	}

	/// Make the buffer cover `count` frames starting at `from`. `false` when the file ran
	/// out first — the partial frame, if any, is padded with silence so indexing stays honest.
	fn buffered(&mut self, from: u64, count: usize) -> bool {
		let wanted = from + count as u64;
		loop {
			let held = self.buffer_start + (self.buffer.len() / self.channels) as u64;
			if held >= wanted {
				return true;
			}
			for _ in 0..self.channels {
				match self.input() {
					Some(sample) => self.buffer.push_back(sample),
					None => {
						while !self.buffer.len().is_multiple_of(self.channels) {
							self.buffer.push_back(0.0);
						}
						return false;
					}
				}
			}
		}
	}

	/// One sample of the buffered input, by source frame and channel. Zero out of range,
	/// which only the padded end of the file can reach.
	fn frame_sample(&self, frame: u64, channel: usize) -> f32 {
		let index = (frame - self.buffer_start) as usize * self.channels + channel;
		self.buffer.get(index).copied().unwrap_or(0.0)
	}

	/// Drop buffered frames before `keep_from` — nothing looks behind the current anchor.
	fn trim(&mut self, keep_from: u64) {
		let frames = keep_from.saturating_sub(self.buffer_start) as usize;
		let drop = (frames * self.channels).min(self.buffer.len());
		self.buffer.drain(..drop);
		self.buffer_start += (drop / self.channels) as u64;
	}

	/// The block's anchor becomes the playhead: as far behind the next sample to be read as the
	/// buffer still holds past it.
	fn anchored(&self) {
		let held = self.buffer_start as f64 + (self.buffer.len() / self.channels) as f64;
		let frames = (held - self.next_input).max(0.0).ceil() as u64;
		self.publish(frames * self.channels as u64);
	}

	/// How many input frames one output frame is worth. The floor keeps a slider resting near
	/// 0% from asking for a hundredfold stretch of a player the deck is about to pause anyway.
	fn ratio(&self) -> f64 {
		f64::from(self.shared.rate()).max(0.005)
	}

	/// Synthesize one block into `out` — however the current mode makes blocks — or nothing at
	/// all when the input has run out, which is what ends the stream.
	fn synthesize(&mut self) {
		if self.mode == Mode::Vari {
			self.varispeed();
			return;
		}
		self.wsola();
	}

	/// One hop of varispeed: `OVERLAP` output frames read from the input `ratio` frames apart
	/// and linearly interpolated between the two frames each landing falls between. The same
	/// arithmetic as a record played fast, and the pitch moves with the tempo because of it.
	fn varispeed(&mut self) {
		let ratio = self.ratio();
		let base = self.next_input.floor() as u64;

		// The hops, plus the frame the last interpolation reaches into, plus one for the
		// fractional start. `false` means the file ended inside the window: the loop below then
		// stops at the last real frame rather than interpolating into the silent padding.
		let wanted = (OVERLAP as f64 * ratio).ceil() as usize + 2;
		let complete = self.buffered(base, wanted);
		let held = self.buffer_start + (self.buffer.len() / self.channels) as u64;

		for hop in 0..OVERLAP {
			let at = self.next_input + hop as f64 * ratio;
			let frame = at.floor() as u64;
			if !complete && frame + 1 >= held {
				break;
			}
			let fade = (at - at.floor()) as f32;
			for channel in 0..self.channels {
				let here = self.frame_sample(frame, channel);
				let next = self.frame_sample(frame + 1, channel);
				self.out.push_back(here + (next - here) * fade);
			}
		}

		// Unconditionally, even when the loop stopped early: the anchor has to keep moving past
		// the end of the file, or the next call would ask for the same frames and never finish.
		self.next_input += OVERLAP as f64 * ratio;
		self.anchored();
		self.trim(self.next_input.floor() as u64);
	}

	/// Synthesize one WSOLA block into `out`, or let the tail out when the file ends.
	fn wsola(&mut self) {
		let ratio = self.ratio();
		let base = (self.next_input.floor() as u64).max(self.buffer_start);

		if !self.primed {
			// No tail to align to yet: the first window passes through, half emitted as is,
			// half becoming the tail the next block fades against.
			if !self.buffered(base, WINDOW) {
				self.out.extend(self.tail.drain(..));
				return;
			}
			for frame in 0..OVERLAP {
				for channel in 0..self.channels {
					self.out
						.push_back(self.frame_sample(base + frame as u64, channel));
				}
			}
			self.tail.clear();
			for frame in 0..OVERLAP {
				for channel in 0..self.channels {
					self.tail
						.push(self.frame_sample(base + (OVERLAP + frame) as u64, channel));
				}
			}
			self.primed = true;
		} else {
			if !self.buffered(base, WINDOW + SEARCH) {
				// The tail is real audio that already faded in once: it goes out whole, and
				// the next call finds everything empty and ends the stream.
				self.out.extend(self.tail.drain(..));
				return;
			}

			// The search: which start, within SEARCH frames of ideal, continues the tail's
			// waveform best? Plain correlation, decimated — the peak is broad at these hops.
			let mut best = (f64::MIN, 0u64);
			for offset in 0..SEARCH as u64 {
				let mut score = 0.0_f64;
				for frame in (0..OVERLAP).step_by(CORRELATION_STEP) {
					let held = self.tail[frame * self.channels];
					let candidate = self.frame_sample(base + offset + frame as u64, 0);
					score += f64::from(held) * f64::from(candidate);
				}
				if score > best.0 {
					best = (score, offset);
				}
			}
			let chosen = base + best.1;

			// The crossfade, linear over the whole half-window: the tail hands over to the
			// aligned segment, and the segment's second half becomes the next tail.
			for frame in 0..OVERLAP {
				let fade = frame as f32 / OVERLAP as f32;
				for channel in 0..self.channels {
					let held = self.tail[frame * self.channels + channel];
					let incoming = self.frame_sample(chosen + frame as u64, channel);
					self.out.push_back(held * (1.0 - fade) + incoming * fade);
				}
			}
			for frame in 0..OVERLAP {
				for channel in 0..self.channels {
					self.tail[frame * self.channels + channel] =
						self.frame_sample(chosen + (OVERLAP + frame) as u64, channel);
				}
			}
		}

		// The tempo change is exactly this line: output advanced one hop, input advances
		// `ratio` hops.
		self.next_input += OVERLAP as f64 * ratio;
		self.anchored();
		self.trim(self.next_input.floor() as u64);
	}
}

impl<S: Source> Iterator for Stretched<S> {
	type Item = Sample;

	/// The hand's record while there is a hand on it (Q98), and the stream otherwise — faded
	/// back in from wherever the hand left the level, so letting go of a still record is not a
	/// click. A record under a hand never ends: the hand decides, not the file.
	fn next(&mut self) -> Option<Sample> {
		if self.shared.hand.load(Ordering::Relaxed) {
			return Some(self.scratched());
		}
		if let Some(scratch) = self.scratch.take() {
			// Let go without a seek: the decoder never moved, so neither has the playhead.
			self.shared
				.position
				.store(scratch.resumed, Ordering::Relaxed);
			self.level = scratch.level;
		}

		let sample = self.flowing()?;
		if self.level < 1.0 {
			self.level = (self.level + 1.0 / RETURN).min(1.0);
			return Some(sample * self.level);
		}
		Some(sample)
	}
}

impl<S: Source> Stretched<S> {
	/// The stream as the decoder and the rate make it.
	fn flowing(&mut self) -> Option<Sample> {
		let mode = self.shared.mode();
		if mode != self.mode {
			self.switch(mode);
		}

		if self.mode != Mode::Through {
			if let Some(sample) = self.out.pop_front() {
				return Some(sample);
			}
			self.synthesize();
			return self.out.pop_front();
		}

		// Pass-through — draining first what a re-timing mode may have left buffered, so those
		// samples play rather than vanish.
		let sample = self.buffer.pop_front().or_else(|| self.input());
		if sample.is_some() {
			self.pending += 1;
			if self.pending == FLUSH {
				self.flush();
			}
		} else {
			// The file ran out: the last partial batch still happened.
			self.flush();
		}
		sample
	}
}

impl<S: Source> Source for Stretched<S> {
	/// `None` deliberately, not the decoder's: the rate makes the output a different length
	/// from the input, so any finite promise would be wrong. `None` reads as "one span,
	/// unknown length", which is what every file the app opens is (see `audio::scan`) — and it
	/// is what lets the resampler behind the mixer be built once and then left alone, because
	/// nothing downstream ever needs to read this source's rate twice (see the header). That
	/// holds only while a player holds one file in its life: a player loaded again would play
	/// the new file at this one's rate, which is why every load gets a fresh one (PLAN Q84).
	fn current_span_len(&self) -> Option<usize> {
		None
	}

	fn channels(&self) -> ChannelCount {
		self.inner.channels()
	}

	fn sample_rate(&self) -> SampleRate {
		self.inner.sample_rate()
	}

	fn total_duration(&self) -> Option<Duration> {
		self.inner.total_duration()
	}

	fn try_seek(&mut self, position: Duration) -> Result<(), SeekError> {
		self.inner.try_seek(position)?;
		// Only after the decoder agreed: a seek that failed left the playhead where it was,
		// and the model must not claim a move the audio did not make (PLAN §14b).
		self.pending = 0;
		self.fed = self.shared.samples(position);
		self.read = self.fed;
		self.round = None;
		self.turned = (0, 0);
		self.publish(0);
		self.align();
		// A seek under the hand (Q98) is the app putting the decoder where the hand left the
		// record: the hand starts again from there, still, and silent until it lets go.
		if self.scratch.take().is_some() {
			self.shared
				.moved
				.store(0.0_f64.to_bits(), Ordering::Relaxed);
			self.level = 0.0;
		}
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use rodio::buffer::SamplesBuffer;
	use std::num::NonZero;

	/// A tiny two-channel source with recognisable samples.
	fn source(samples: Vec<f32>) -> SamplesBuffer {
		SamplesBuffer::new(
			NonZero::new(2).expect("two channels"),
			NonZero::new(4).expect("four frames a second"),
			samples,
		)
	}

	#[test]
	fn the_wrapper_changes_nothing_and_counts_everything() {
		// Arrange: numbered samples, so reordering or dropping one would show.
		let samples: Vec<f32> = (0..20).map(|n| n as f32).collect();
		let shared = Arc::new(Shared::default());
		let wrapped = Stretched::new(source(samples.clone()), Arc::clone(&shared));

		// Act / Assert: pass-through, sample for sample.
		assert_eq!(wrapped.collect::<Vec<f32>>(), samples);

		// Twenty interleaved samples at two channels and four frames a second: 2.5 seconds
		// of the file consumed, counted on the file's own clock.
		assert_eq!(shared.position(), Duration::from_millis(2_500));
	}

	#[test]
	fn a_seek_moves_the_count_to_where_the_decoder_landed() {
		// Arrange: consume a little first, so the reset is visible.
		let shared = Arc::new(Shared::default());
		let mut wrapped = Stretched::new(
			source((0..20).map(|n| n as f32).collect()),
			Arc::clone(&shared),
		);
		for _ in 0..10 {
			wrapped.next();
		}

		// Act
		wrapped
			.try_seek(Duration::from_secs(1))
			.expect("a buffer seeks");

		// Assert: the file's timeline, not the consumption so far.
		assert_eq!(shared.position(), Duration::from_secs(1));

		// And the fader survives a load, because it is a fader: only the playhead resets.
		shared.set_rate(1.5);
		shared.loaded(4, 2);
		assert_eq!(shared.position(), Duration::ZERO);
		assert_eq!(shared.rate(), 1.5);
	}

	/// Four seconds of a stereo ramp at 44.1 kHz, every frame a different level, so where a
	/// playhead is can be read off what it plays; wrapped, with the whole of it as its groove
	/// once a hand takes hold.
	fn record() -> (Vec<f32>, Arc<Shared>, Stretched<SamplesBuffer>) {
		let frames = 4 * RATE as usize;
		let ramp: Vec<f32> = (0..frames)
			.flat_map(|frame| [frame as f32 / frames as f32; 2])
			.collect();
		let shared = Arc::new(Shared::default());
		let wrapped = Stretched::new(
			SamplesBuffer::new(
				NonZero::new(2).expect("two channels"),
				NonZero::new(RATE).expect("a rate"),
				ramp.clone(),
			),
			Arc::clone(&shared),
		);
		(ramp, shared, wrapped)
	}

	/// This many seconds of a record's output.
	fn pull(wrapped: &mut Stretched<SamplesBuffer>, seconds: f64) -> Vec<f32> {
		(0..(seconds * f64::from(RATE)) as usize * 2)
			.map(|_| wrapped.next().expect("a record under a hand never ends"))
			.collect()
	}

	/// The ramp's level at a frame: what playing on from there sounds like.
	fn level_at(frame: f64) -> f64 {
		frame / (4.0 * f64::from(RATE))
	}

	#[test]
	fn a_record_under_the_hand_plays_what_the_hand_does() {
		// Arrange: a second played, then taken hold of, its groove there.
		let (ramp, shared, mut wrapped) = record();
		pull(&mut wrapped, 1.0);
		shared.grab();
		let load = shared.groove.ticket();
		shared.groove.land(
			load,
			Groove {
				start: 0,
				samples: ramp,
			},
		);
		// Within one published batch: the player tells the playhead every 512 frames, 11.6 ms.
		let at = |expected: f64| (shared.position().as_secs_f64() - expected).abs() < 0.015;

		// Act / Assert: held still, it is silent within milliseconds — a cartridge on a still
		// record — and stays where it was taken hold of.
		let still = pull(&mut wrapped, 0.05);
		assert!(
			still[still.len() - 200..]
				.iter()
				.all(|sample| sample.abs() < 1e-3)
		);
		assert!(at(1.0), "{:?}", shared.position());

		// Pushed a quarter of a second on, it gets there, sounding on the way.
		shared.move_hand(0.25);
		let forward = pull(&mut wrapped, 0.3);
		assert!(at(1.25), "{:?}", shared.position());
		assert!(
			forward.iter().any(|sample| sample.abs() > 0.1),
			"silent going forward"
		);

		// Pulled back to a quarter of a second *before* where it was taken, it plays backwards
		// to there: what the decoder alone could never do.
		shared.move_hand(-0.25);
		let backward = pull(&mut wrapped, 0.4);
		assert!(at(0.75), "{:?}", shared.position());
		assert!(
			backward.iter().any(|sample| sample.abs() > 0.1),
			"silent going back"
		);

		// Let go with no seek, it plays on from where the hand took hold — the decoder never
		// moved — faded back in within ~6 ms, so 50 ms on it is the ramp itself.
		shared.let_go();
		let after = pull(&mut wrapped, 0.05);
		let last = f64::from(*after.last().expect("samples"));
		let expected = level_at(f64::from(RATE) + 0.05 * f64::from(RATE) - 1.0);
		assert!((last - expected).abs() < 1e-6, "{last} against {expected}");
	}

	#[test]
	fn a_seek_under_the_hand_starts_it_again_still_where_the_seek_landed() {
		// Arrange: a scratch under way, which is what the app seeks out of at the release.
		let (ramp, shared, mut wrapped) = record();
		pull(&mut wrapped, 1.0);
		shared.grab();
		let load = shared.groove.ticket();
		shared.groove.land(
			load,
			Groove {
				start: 0,
				samples: ramp,
			},
		);
		shared.move_hand(0.25);
		pull(&mut wrapped, 0.3);

		// Act
		wrapped
			.try_seek(Duration::from_secs(2))
			.expect("a buffer seeks");

		// Assert: the hand is still and silent at the new place, the old move forgotten rather
		// than replayed from there...
		let held = pull(&mut wrapped, 0.1);
		assert!(
			held.iter().all(|sample| sample.abs() < 1e-3),
			"a blip at the seek"
		);
		assert!((shared.position().as_secs_f64() - 2.0).abs() < 0.015);

		// ...and letting go plays on from it.
		shared.let_go();
		let after = pull(&mut wrapped, 0.05);
		let last = f64::from(*after.last().expect("samples"));
		let expected = level_at(2.0 * f64::from(RATE) + 0.05 * f64::from(RATE) - 1.0);
		assert!((last - expected).abs() < 1e-6, "{last} against {expected}");
	}

	/// The record above going round from one second to one and a half, its audio already there,
	/// from a tenth of a second before the start.
	fn looping() -> (Vec<f32>, Arc<Shared>, Stretched<SamplesBuffer>) {
		let (ramp, shared, wrapped) = record();
		shared.go_round(Duration::from_secs(1), Duration::from_millis(1_500));
		let turn = shared.round.ticket();
		shared.round.land(turn, round(&ramp));
		(ramp, shared, wrapped)
	}

	/// What the engine decodes for that loop.
	fn round(ramp: &[f32]) -> Groove {
		let start = u64::from(RATE) * 9 / 10;
		Groove {
			start,
			samples: ramp[2 * start as usize..].to_vec(),
		}
	}

	#[test]
	fn a_loop_goes_round_to_the_sample_and_plays_on_out_of_it() {
		// Arrange
		let (ramp, shared, mut wrapped) = looping();
		let (start, end, seam) = (2 * RATE as usize, 3 * RATE as usize, SEAM as usize);

		// Act: into the loop, and twice round it.
		let out = pull(&mut wrapped, 2.5);

		// Assert: the file as it is up to the first jump, then the loop again and again, each
		// round exactly as long as the last — but for the few milliseconds of its seam.
		assert_eq!(
			out[..end - seam],
			ramp[..end - seam],
			"before the first jump"
		);
		for turn in 0..2 {
			let from = end + turn * (end - start);
			assert_eq!(
				out[from..from + end - start - seam],
				ramp[start..end - seam],
				"round {turn}"
			);
		}
		// The seam fades towards what comes just before the start, so the jump is one step of the
		// ramp and not the half second's worth it would be.
		let jump = (out[end] - out[end - 2]).abs();
		assert!(jump < 0.001, "a jump of {jump} at the seam");
		// A tenth of a second into the next round, that is where the playhead is.
		let into = pull(&mut wrapped, 0.1);
		assert!((shared.position().as_secs_f64() - 1.1).abs() < 0.015);

		// Let go of, it finishes the round and plays on into the file, not a sample missing: the
		// decoder was left standing at the end.
		shared.go_straight();
		let after = pull(&mut wrapped, 1.0);
		let from = start + into.len();
		assert_eq!(after[..], ramp[from..from + after.len()]);
	}

	#[test]
	fn a_loop_whose_audio_is_late_is_joined_in_time() {
		// Arrange: the loop set, and nothing decoded yet.
		let (ramp, shared, mut wrapped) = record();
		shared.go_round(Duration::from_secs(1), Duration::from_millis(1_500));
		let turn = shared.round.ticket();

		// Act: 0.2 s past the end before the audio arrives.
		let straight = pull(&mut wrapped, 1.7);
		assert_eq!(straight[..], ramp[..straight.len()], "it plays on");
		shared.round.land(turn, round(&ramp));
		let joined = pull(&mut wrapped, 0.1);

		// Assert: 0.2 s into the loop, where it would have been — not back at the start, which
		// would put it out with the other player.
		let at = 2 * (f64::from(RATE) * 1.2).round() as usize;
		assert_eq!(joined[..], ramp[at..at + joined.len()]);

		// Audio for a loop already let go of is refused.
		shared.go_round(Duration::from_secs(1), Duration::from_secs(2));
		let stale = shared.round.ticket();
		shared.go_straight();
		shared.round.land(stale, round(&ramp));
		assert!(shared.round.landed().is_none());
	}

	#[test]
	fn a_loop_goes_round_at_any_rate_with_the_playhead_inside_it() {
		for locked in [false, true] {
			// Arrange: 150%, varispeed and then under the key lock.
			let (_, shared, mut wrapped) = looping();
			shared.set_rate(1.5);
			shared.set_lock(locked);
			// Two thirds of a second of output reach the start of the loop.
			pull(&mut wrapped, 0.8);

			// Act / Assert: for two seconds of output, six rounds, the playhead stays in the loop
			// and what is heard is what is there. A block reads ahead of the playhead, and a block
			// of 1024 frames at 150% is 35 ms.
			let mut turns = 0;
			let mut was = shared.position();
			for _ in 0..200 {
				let heard = pull(&mut wrapped, 0.01);
				let at = shared.position();
				turns += u32::from(at < was);
				was = at;
				assert!(
					(0.999..1.501).contains(&at.as_secs_f64()),
					"locked {locked}: {at:?}"
				);
				for sample in heard {
					let second = f64::from(sample) * 4.0;
					assert!(
						(0.99..1.51).contains(&second),
						"locked {locked}: {second} s was heard"
					);
				}
			}
			assert!((5..=7).contains(&turns), "locked {locked}: {turns} rounds");
		}
	}

	#[test]
	fn a_loop_shorter_than_a_block_or_its_own_seam_still_goes_round() {
		// Arrange: 15 ms, a thirty-second of a beat at 125 BPM, and 4 ms, less than the seam.
		for millis in [15, 4] {
			for locked in [None, Some(false), Some(true)] {
				let (ramp, shared, mut wrapped) = record();
				let start = Duration::from_secs(1);
				shared.go_round(start, start + Duration::from_millis(millis));
				let turn = shared.round.ticket();
				shared.round.land(turn, round(&ramp));
				if let Some(locked) = locked {
					shared.set_rate(1.5);
					shared.set_lock(locked);
				}
				pull(&mut wrapped, 1.2);

				// Act / Assert: the playhead never leaves it, though a block is several rounds.
				let end = 1.0 + millis as f64 / 1_000.0;
				let mut heard = Vec::new();
				for _ in 0..50 {
					heard.extend(pull(&mut wrapped, 0.01));
					let at = shared.position().as_secs_f64();
					assert!(
						(0.9999..end + 0.0001).contains(&at),
						"{millis} ms, {locked:?}: the playhead at {at}"
					);
				}

				// And no click where it turns. At the track's own speed, the largest step is the
				// fade's: the whole loop's climb undone over the seam, half the loop at least.
				if locked.is_none() {
					let step = heard
						.windows(3)
						.map(|three| (three[2] - three[0]).abs())
						.fold(0.0, f32::max);
					let climb = 1.0 / ramp.len() as f32 * 2.0;
					assert!(
						step < climb * 4.0,
						"{millis} ms: a step of {} frames' climb",
						step / climb
					);
				}
			}
		}
	}

	#[test]
	fn a_loop_moved_ahead_is_played_into_and_one_moved_back_is_joined_in_time() {
		for locked in [false, true] {
			// Arrange: at 150%, once round the loop, so that what plays comes from memory.
			let (ramp, shared, mut wrapped) = looping();
			shared.set_rate(1.5);
			shared.set_lock(locked);
			pull(&mut wrapped, 1.2);
			let mut move_to = |start: u64, end: u64| {
				shared.go_round(Duration::from_millis(start), Duration::from_millis(end));
				let turn = shared.round.ticket();
				shared.round.land(turn, round(&ramp));
				let was = shared.position().as_secs_f64();
				let mut places = vec![was];
				for _ in 0..100 {
					pull(&mut wrapped, 0.01);
					places.push(shared.position().as_secs_f64());
				}
				places
			};

			// Act: half a second on, out from under the playhead, and then all the way back.
			let ahead = move_to(1_500, 2_000);
			let back = move_to(1_000, 1_500);

			// Assert: it plays on to the new loop, no step of the playhead longer than a block...
			assert!(ahead[0] < 1.5, "locked {locked}: it began at {}", ahead[0]);
			for step in ahead.windows(2) {
				let step = step[1] - step[0];
				assert!(step < 0.05, "locked {locked}: a leap of {step} s ahead");
			}
			let last = ahead[100];
			assert!((1.5..2.0).contains(&last), "locked {locked}: {last} s");

			// ...and one behind it is joined within a block, a whole loop back from where it was.
			let joined = back.iter().position(|at| *at < 1.5).expect("joined");
			assert!(joined <= 5, "locked {locked}: {joined} steps to join");
			let expected = 1.0 + (last + joined as f64 * 0.015 - 1.0) % 0.5;
			let out = (back[joined] - expected).abs();
			assert!(out < 0.05, "locked {locked}: joined {out} s out of time");
		}
	}

	#[test]
	fn a_groove_decoded_for_the_last_track_is_never_scratched() {
		// Arrange: a hand takes hold, and a new track arrives while its groove is decoding.
		let shared = Shared::default();
		shared.grab();
		let load = shared.groove.ticket();
		shared.loaded(RATE, 2);

		// Act
		shared.groove.land(
			load,
			Groove {
				start: 0,
				samples: vec![1.0; 8],
			},
		);

		// Assert: refused, and the hand was on the last record, not on this one.
		assert!(shared.groove.landed().is_none());
		assert!(!shared.hand.load(Ordering::Relaxed));

		// While one decoded for the track it was taken for is played.
		shared.grab();
		let load = shared.groove.ticket();
		shared.groove.land(
			load,
			Groove {
				start: 0,
				samples: vec![1.0; 8],
			},
		);
		assert!(shared.groove.landed().is_some());
	}

	/// A 44.1 kHz mono sine, in seconds of it — a signal whose pitch a zero-crossing count can
	/// read back out of whatever the wrapper did to it.
	const RATE: u32 = 44_100;
	const SECONDS: f32 = 3.0;
	const TONE: f32 = 440.0;
	fn tone() -> SamplesBuffer {
		let samples: Vec<f32> = (0..(RATE as f32 * SECONDS) as usize)
			.map(|n| (std::f32::consts::TAU * TONE * n as f32 / RATE as f32).sin())
			.collect();
		SamplesBuffer::new(
			NonZero::new(1).expect("mono"),
			NonZero::new(RATE).expect("the rate"),
			samples,
		)
	}

	/// What that tone sounds like coming out: how long it lasted, and at what pitch.
	fn heard(out: &[f32]) -> (f32, f32) {
		let seconds = out.len() as f32 / RATE as f32;
		let crossings = out
			.windows(2)
			.filter(|pair| pair[0] * pair[1] < 0.0)
			.count();
		(seconds, crossings as f32 / 2.0 / seconds)
	}

	#[test]
	fn the_rate_moves_the_tempo_and_the_pitch_with_it_when_the_lock_is_off() {
		// Arrange: 150%, lock off. This is the plain varispeed case, and the one rodio's own
		// speed stage silently refuses to do for a source that reports a single span — which is
		// why the wrapper does it and the stage is left at 1.0 for ever.
		let shared = Arc::new(Shared::default());
		shared.set_rate(1.5);
		let wrapped = Stretched::new(tone(), Arc::clone(&shared));

		// Act
		let out: Vec<f32> = wrapped.collect();
		let (seconds, pitch) = heard(&out);

		// Assert: three seconds of input came out as two, and the tone went up by the same
		// factor — 440 Hz read faster is 660 Hz, exactly the record-pushed-along sound.
		assert!(
			(seconds - SECONDS / 1.5).abs() < 0.1,
			"3 s at 150% is 2 s of output, got {seconds}"
		);
		assert!(
			(pitch - TONE * 1.5).abs() < TONE * 0.02,
			"a 440 Hz tone at 150% should read 660 Hz, read {pitch}"
		);

		// And the playhead ran the *input's* three seconds, not the output's two.
		assert!(
			shared.position() > Duration::from_secs_f32(2.8),
			"the playhead is the file's own clock, got {:?}",
			shared.position()
		);
	}

	#[test]
	fn the_lock_changes_the_tempo_and_leaves_the_pitch_where_it_was() {
		// Arrange: the same 150%, locked this time.
		let shared = Arc::new(Shared::default());
		shared.set_rate(1.5);
		shared.set_lock(true);
		let wrapped = Stretched::new(tone(), Arc::clone(&shared));

		// Act
		let out: Vec<f32> = wrapped.collect();
		let (seconds, pitch) = heard(&out);

		// Assert: the tempo moved — three seconds of input came out as two of output, give
		// or take the windows at the ends.
		assert!(
			(seconds - SECONDS / 1.5).abs() < 0.1,
			"3 s at 150% is 2 s of output, got {seconds}"
		);

		// …and the pitch did not: the sine still crosses zero 880 times a second. This is the
		// whole claim of the key lock, against the 660 Hz the test above reads off the lock.
		assert!(
			(pitch - TONE).abs() < TONE * 0.02,
			"a 440 Hz tone should stay 440 Hz under the lock, read {pitch}"
		);

		// And the playhead ran the *input's* three seconds, not the output's two.
		assert!(
			shared.position() > Duration::from_secs_f32(2.8),
			"the playhead is the file's own clock, got {:?}",
			shared.position()
		);
	}
	#[test]
	fn a_groove_landing_as_it_is_given_up_is_dropped() {
		// Arrange: one thread landing grooves as fast as it can, each saying which ticket it was
		// decoded for.
		let lent = Lent::default();
		let over = AtomicBool::new(false);
		std::thread::scope(|scope| {
			scope.spawn(|| {
				while !over.load(Ordering::Relaxed) {
					let ticket = lent.ticket();
					let groove = Groove {
						start: u64::from(ticket),
						samples: Vec::new(),
					};
					lent.land(ticket, groove);
				}
			});

			// Act: every one of them given up, again and again; none is there afterwards.
			let stale = (0..50_000).find_map(|_| {
				lent.give_up();
				let wanted = u64::from(lent.ticket());
				lent.landed().filter(|groove| groove.start != wanted)
			});
			over.store(true, Ordering::Relaxed);

			// Assert
			assert!(stale.is_none(), "{stale:?} was given up");
		});
	}
}
