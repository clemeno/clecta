//! What is in a file (PLAN §14a, §14c, §14d, §14e): its samples folded down to a small array
//! of amplitudes, where the music inside it starts and stops, how fast it beats, and what key
//! it is in.
//!
//! Pure — no rodio, no iced, no filesystem. `audio::scan` opens the file and hands every sample
//! to a `Scanner`; everything after that is arithmetic, which is why all of it can be checked
//! with no audio device and no window (PLAN §12).
//!
//! The interface is small on purpose: `Scanner` and the `Scan` it produces, `Trim` and the one
//! question anybody asks it, and `column_peak` for reading a finished array back at whatever
//! width a strip happens to be. The three accumulators behind `Scanner` are private — they are
//! how it works, not what it offers, and their tests reach them directly from inside this module
//! because a seam inside a module is still a seam.
//!
//! What is **not** here any more is the strip's own geometry (Q46): `sweep_band` and
//! `seek_fraction` take a width in pixels and never ask this module anything, so they live with
//! the widget that draws them.

use std::time::Duration;

/// The most amplitudes a scan keeps. A finished scan holds between half this and this, so
/// the array is always at least as detailed as the widest panel anyone will drag the
/// window to and still small enough to clone into a `Message` without thinking about it.
const MAX_COLUMNS: usize = 2048;

/// A scan in progress: the running maximum of the samples seen so far, folded into a
/// bounded array whatever the length of the file.
///
/// The problem this solves is that the number of samples is **not known in advance** — a
/// stream has no duration at all (PLAN §7), so the samples-per-column cannot be worked out
/// up front. Instead every sample starts as its own column and the array is *halved* each
/// time it fills, doubling the samples each column stands for. One pass, no allocation
/// after the first `MAX_COLUMNS`, and the halvings together cost less than the final pass
/// over the array: each one touches half as many elements as the one before.
#[derive(Debug)]
struct Fold {
	columns: Vec<f32>,
	/// How many samples one finished column stands for. Doubles at every halving.
	per_column: u32,
	/// The loudest sample in the column being built, and how many are in it so far.
	current: f32,
	filled: u32,
}

impl Default for Fold {
	fn default() -> Self {
		Self {
			columns: Vec::new(),
			// One sample per column to begin with: the halving below is what coarsens it,
			// and starting at zero would divide by nothing.
			per_column: 1,
			current: 0.0,
			filled: 0,
		}
	}
}

impl Fold {
	/// Add one decoded sample.
	///
	/// Channels are not separated: a stereo file folds both into the same column, which is
	/// what an amplitude envelope wants and what makes this independent of the channel
	/// count the decoder happens to report.
	///
	/// `f32::max` returns the other operand when one is `NaN`, so a decoder that emits one
	/// cannot poison the whole column — which is the behaviour we want and the reason the
	/// comparison is written this way round.
	pub fn push(&mut self, sample: f32) {
		self.current = self.current.max(sample.abs());
		self.filled += 1;

		if self.filled == self.per_column {
			self.columns.push(self.current);
			self.current = 0.0;
			self.filled = 0;

			if self.columns.len() == MAX_COLUMNS {
				self.halve();
			}
		}
	}

	/// Fold pairs of columns into one, halving the array and doubling what a column means.
	fn halve(&mut self) {
		for index in 0..MAX_COLUMNS / 2 {
			self.columns[index] = self.columns[2 * index].max(self.columns[2 * index + 1]);
		}
		self.columns.truncate(MAX_COLUMNS / 2);
		self.per_column *= 2;
	}

	/// The finished scan.
	///
	/// The partly-filled last column is kept rather than dropped: on a short file it is a
	/// real part of the sound, and on a long one it is the end of the track, which is
	/// exactly where an eye goes.
	pub fn finish(mut self) -> Vec<f32> {
		if self.filled > 0 {
			self.columns.push(self.current);
		}
		self.columns
	}
}

/// The quietest sample that still counts as music, as a fraction of full scale.
///
/// −50 dBFS. Digital silence is 0 and a mastered track sits within a few dB of 1, so
/// anything in between is a judgement — and this is the knob for it. Low enough that a fade
/// is not clipped and a quiet intro is not mistaken for the leader; high enough to sit above
/// the dither and the tape hiss a rip carries, which are the two things that would otherwise
/// make every file's music start at sample zero.
///
/// `ponytail:` one threshold for every file, rather than one derived from the track's own
/// noise floor. A vinyl rip with a loud floor reads as music throughout and simply gets no
/// trim, which is the same answer as not having scanned it. The upgrade is a percentile of
/// the file's own amplitudes, which needs the whole array kept rather than a running pair.
const SILENCE: f32 = 0.003_162_3;

/// Where the music actually sits inside a file (PLAN §14c).
///
/// Both ends are measured from the start of the file, so `start` is what to seek to and
/// `end` is when the track is over as far as anybody listening is concerned. A file with no
/// leader and no run-out gives `0` and its full length, which is why there is no separate
/// "this file needs no trimming" state — the numbers say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trim {
	pub start: Duration,
	pub end: Duration,
}

impl Trim {
	/// How long the music itself runs: the file's length with the leader and the run-out taken
	/// off, which is what a set is actually made of (PLAN §14c).
	///
	/// Derived, never stored. The two edges are already in the cache and this is arithmetic on
	/// them — a third number written beside them would be a third number that can disagree with
	/// them, and the one that is wrong would be the one on screen.
	///
	/// `saturating_sub` for a subtraction that cannot underflow today: `end` is one past the
	/// last loud sample and `start` is the first, so a `Trim` that exists has `end > start`. It
	/// is here because this draws a column, and a panic in a column is not worth two characters.
	pub fn music(self) -> Duration {
		self.end.saturating_sub(self.start)
	}
}

/// What one decode of a whole file works out about it (PLAN §14a, §14c, §14d).
///
/// Three answers from one pass, because the pass is the expensive part: the array the waveform
/// draws, where the music inside the file starts and stops, and how fast it beats. Splitting them
/// into three functions would mean decoding every track three times for facts that arrive
/// together.
///
/// Declared here rather than in `audio`, which is the module that produces it, so that `cache`
/// can name it without depending on the one module that knows rodio exists (PLAN §4). Nothing
/// in it is about playback: it is three numbers about a file, and the three accumulators that
/// find them are its neighbours.
///
/// `Clone` because it travels inside a `Message` (PLAN §5), which iced requires to be one —
/// eight kilobytes of amplitudes copied once per track loaded. `PartialEq` so a test can say
/// "what came back out of the store is what went in" in one line rather than three.
#[derive(Debug, Clone, PartialEq)]
pub struct Scan {
	pub peaks: Vec<f32>,
	/// `None` for a file with nothing above the silence threshold in it (PLAN §14c).
	pub trim: Option<Trim>,
	/// Beats per minute, and `None` for a file with no tempo to find: silence, speech, or a
	/// recording too short to hold a few beats (PLAN §14d).
	pub tempo: Option<f32>,
	/// The musical key, and `None` for a file with no key to find: silence, or a recording
	/// too short to fill a single analysis frame (PLAN §14e).
	pub key: Option<Key>,
	/// What the band above the players draws: the loudness close up, and where the bars start
	/// (PLAN §14f).
	pub rhythm: Rhythm,
}

/// How far apart the rhythm envelope's loudnesses are (PLAN §14f).
///
/// Ten milliseconds, because the band shows about eight seconds across a window's width — a
/// step is then a pixel or two, and a kick drum, which lasts some fifty, is several steps wide
/// and has an edge an eye can line up with another. Finer would be detail nobody can see at
/// that width; coarser would round a kick's onset to the same step as the beat beside it.
pub const RHYTHM_STEP: Duration = Duration::from_millis(10);

/// A track's rhythm, close up (PLAN §14f): what the band above the players scrolls past the
/// playhead, and the bar grid drawn over it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rhythm {
	/// The loudness every `RHYTHM_STEP` from the top of the file, `0..=255` of the loudest step.
	///
	/// Loudness rather than the peaks the strip draws: a mastered track's peaks sit near full
	/// scale almost everywhere, so its kicks do not stand out of them, where they stand well out
	/// of its loudness. One byte a step because nothing that draws it can show more than 256
	/// levels in a lane forty pixels high, and a four-minute track is then 24 kilobytes.
	pub envelope: Vec<u8>,
	/// Where a bar starts, measured from the top of the file — the first one, so every bar line
	/// is this plus a whole number of four-beat bars at the tempo, and every beat line is this
	/// plus a whole number of beats. `None` when the file has no tempo to build a grid from.
	pub downbeat: Option<Duration>,
}

/// One of the twenty-four keys a track can be in (PLAN §14e).
///
/// A pitch class and a mode rather than a name, so the store writes one byte and the label
/// is worked out where it is printed. Sharps only in the labels — one spelling per pitch
/// class, because a column that shows G♭ for one file and F♯ for the next reads as two keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
	/// The tonic as a pitch class, `0..12` with C at 0.
	pub root: u8,
	pub minor: bool,
}

impl Key {
	/// What the column prints: the tonic's name, with an `m` for the minor keys — `C`,
	/// `F♯m`. The names DJs and tags use, rather than the Camelot wheel's numbers, because
	/// a number system is a convention on top of this one and can be added where this is
	/// printed.
	pub fn label(self) -> String {
		const NAMES: [&str; 12] = [
			"C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
		];
		let name = NAMES[usize::from(self.root) % 12];
		if self.minor {
			format!("{name}m")
		} else {
			name.to_string()
		}
	}
}

/// The two edges of the music, found in the same pass that folds the waveform.
///
/// Sample-exact rather than read off the finished peak array, which is the whole reason this
/// is a second accumulator instead of two lines in `column_peak`'s caller: a scan holds at
/// most 2048 columns however long the file, so one column of a five-minute track is a sixth
/// of a second. Trimming to a *column* would clip the first transient or leave a sixth of a
/// second of leader — audible either way, and this costs one comparison per sample.
#[derive(Debug, Default)]
struct Edges {
	/// How many samples have been pushed, which is also the index of the next one.
	seen: u64,
	/// The first sample above the threshold, and one past the last.
	first: Option<u64>,
	last: u64,
}

impl Edges {
	/// Add one decoded sample, the same one `Fold::push` is given.
	///
	/// `>` and not `>=`, so a file of digital silence has no edges at all rather than edges
	/// at its two ends. A `NaN` fails the comparison and therefore reads as silence, which is
	/// the same answer `Fold` gives it.
	pub fn push(&mut self, sample: f32) {
		self.seen += 1;

		if sample.abs() > SILENCE {
			self.first.get_or_insert(self.seen - 1);
			self.last = self.seen;
		}
	}

	/// The edges as times, or `None` for a file with no music in it at all — which is a real
	/// answer worth storing rather than a failure: it is what stops the app trimming a track
	/// of pure silence down to nothing.
	///
	/// `rate` and `channels` are the stream's, and the product is how many samples a second
	/// of the file holds: the decoder interleaves channels, so a stereo second is twice the
	/// sample rate. Zero for either is impossible from rodio (both are `NonZero`) and is
	/// guarded anyway, because this divides by it.
	pub fn finish(self, rate: u32, channels: u16) -> Option<Trim> {
		let per_second = f64::from(rate) * f64::from(channels);
		let first = self.first?;
		if per_second <= 0.0 {
			return None;
		}

		Some(Trim {
			start: Duration::from_secs_f64(first as f64 / per_second),
			end: Duration::from_secs_f64(self.last as f64 / per_second),
		})
	}
}

/// How many interleaved samples one envelope bin covers (PLAN §14d).
///
/// A power of two for no reason other than habit; what matters is the *time* it works out to,
/// which is 11.6 ms of a mono 44.1 kHz file and 5.8 ms of a stereo one. Both are short enough
/// to put a kick drum in a bin of its own — a beat has to be locatable to a few milliseconds or
/// the tempo it implies is wrong in the first decimal — and long enough that a five-minute
/// track is a few tens of thousands of bins rather than millions.
const TEMPO_BIN: u32 = 512;

/// The tempi the search is allowed to answer with, in beats per minute.
///
/// Deliberately *not* folded into a narrower window (PLAN §14d): a detector that quietly doubles
/// a 70 and halves a 174 is one that cannot be argued with, and the answer to an octave that
/// lands wrong is a person looking at it, not a constant. The range is the range of tempi people
/// actually mix, and nothing outside it is worth reporting.
const MIN_BPM: f32 = 65.0;
const MAX_BPM: f32 = 200.0;

/// How much of the best period's agreement half that period needs to be taken instead (PLAN Q110).
const NEARLY: f32 = 0.9;

/// How far before a beat's loudest rise its attack can start, in seconds (PLAN Q111).
const ATTACK: f64 = 0.035;

/// How much of an attack's strongest onset an earlier one needs to be its start (PLAN Q111).
const CLEAR: f32 = 2.0 / 3.0;

/// Added before taking a logarithm, so a bin of digital silence is a small number rather than
/// negative infinity — which would make every difference either side of it meaningless.
const QUIET: f32 = 1e-6;

/// A tempo being worked out, in the same pass that folds the waveform and finds the edges
/// (PLAN §14d).
///
/// The third accumulator on one decode, and the reason it is a third rather than a second pass
/// is the same reason `Edges` is: the file is already being read a sample at a time, and the only
/// expensive thing about any of this is the decoding.
///
/// What it keeps is a *loudness envelope* — one number per `TEMPO_BIN` samples — because a tempo
/// is not in the samples themselves but in when they get suddenly louder. Everything else happens
/// in `finish`, on an array a thousandth the size of the file.
///
/// `ponytail:` the envelope is unbounded — one `f32` per 512 samples, so 400 KB for a ten-minute
/// stereo track, held only while the scan runs. `Fold` halves itself instead, which this cannot
/// do: halving would coarsen the time resolution the whole answer rests on. Cap the *analysed*
/// length instead if a two-hour recording ever needs to be scanned.
#[derive(Debug, Default)]
struct Tempo {
	bins: Vec<f32>,
	/// The bin being filled: the sum of the sample magnitudes in it, and how many there are.
	current: f32,
	filled: u32,
}

impl Tempo {
	/// Add one decoded sample, the same one `Fold` and `Edges` are given.
	///
	/// Channels are summed together like the waveform's, because a beat is in both of them and
	/// the sum is the loudest thing about it.
	///
	/// A `NaN` is skipped rather than added: it would poison its bin, and then the two
	/// differences either side of that bin, and a decoder that emits one must not be able to
	/// invent an onset.
	pub fn push(&mut self, sample: f32) {
		if sample.is_finite() {
			self.current += sample.abs();
		}
		self.filled += 1;

		if self.filled == TEMPO_BIN {
			self.bins.push(self.current);
			self.current = 0.0;
			self.filled = 0;
		}
	}

	/// The tempo in beats per minute, or `None` when the file has none to give: silence, a
	/// recording too short to hold a few beats, or a stream whose rate could not be read — and
	/// the rhythm the band above the players draws, which the same envelope and the same period
	/// give for almost nothing (PLAN §14f).
	///
	/// The partly-filled last bin is **dropped**, unlike the waveform's, and the difference is
	/// what the two arrays are for: a bin holding half as many samples is quieter through no
	/// fault of the music, and this array is read as a series of loudness *changes*.
	pub fn finish(self, rate: u32, channels: u16) -> (Option<f32>, Rhythm) {
		let per_bin = f64::from(TEMPO_BIN) / (f64::from(rate) * f64::from(channels));
		if per_bin <= 0.0 || !per_bin.is_finite() {
			return (None, Rhythm::default());
		}

		let envelope = envelope(&self.bins, per_bin);
		let onsets = onsets(&self.bins);
		let Some(period) = period(&onsets, per_bin) else {
			return (
				None,
				Rhythm {
					envelope,
					downbeat: None,
				},
			);
		};
		let bpm = 60.0 / (f64::from(period) * per_bin);

		// The store keeps whatever comes out of here and the column prints it, so the one number
		// that must not leave this function is one that could be drawn as a tempo and is not.
		if !(bpm.is_finite() && bpm > 0.0) {
			return (
				None,
				Rhythm {
					envelope,
					downbeat: None,
				},
			);
		}

		// A rise is the one *into* the bin after its index, so a beat found at index `n` is a
		// beat in bin `n + 1` — and somewhere in it, so its middle is the best guess.
		let attack = (ATTACK / per_bin) as usize;
		let downbeat = downbeat(&rises(&self.bins), &onsets, period, attack)
			.map(|at| (f64::from(at) + 1.5) * per_bin);
		(
			Some(bpm as f32),
			Rhythm {
				envelope,
				downbeat: downbeat.map(Duration::from_secs_f64),
			},
		)
	}
}

/// The beat period in bins, to a thousandth of one, or `None` when the onsets beat at nothing in
/// the range asked about (PLAN §14d).
fn period(onsets: &[f32], per_bin: f64) -> Option<f32> {
	// The slowest tempo asked about, in bins, which is also the shortest useful recording:
	// a comparison with nothing like two of the longest beats to run over says nothing.
	let longest = (60.0 / (f64::from(MIN_BPM) * per_bin)).round() as usize;
	let shortest = (60.0 / (f64::from(MAX_BPM) * per_bin)).round() as usize;
	// Two bins is the floor, not one: the refining pass sweeps a bin either side of what this
	// finds, and a period it could walk down to zero is a division by nothing. Reachable only
	// from a stream of a couple of kilohertz, which is why it is a guard and not a feature.
	if shortest < 2 || onsets.len() < 2 * longest {
		return None;
	}

	// How well the track agrees with itself at every lag of up to four of the longest beats, with
	// each onset spread half into the bins beside it: a beat of 112.5 bins, which is 100 BPM at
	// 48 kHz, falls between two of them every other time.
	let beside = |index: Option<usize>| {
		index
			.and_then(|index| onsets.get(index))
			.copied()
			.unwrap_or(0.0)
	};
	let spread: Vec<f32> = onsets
		.iter()
		.enumerate()
		.map(|(index, onset)| {
			onset + (beside(index.checked_sub(1)) + beside(Some(index + 1))) / 2.0
		})
		.collect();
	let agreements: Vec<f32> = (0..=4 * longest)
		.map(|lag| agreement(&spread, lag))
		.collect();

	// The coarse pass, by halves of a bin: the period whose first four multiples agree best. A bar
	// agrees with itself where one beat may not, and a dotted rhythm's multiples mostly fall
	// between beats (PLAN Q99, Q110).
	let bar = |period: f32| -> f32 {
		(1..=4_u8)
			.map(|beats| period * f32::from(beats))
			.map(|lag| agreements[lag.floor() as usize].max(agreements[lag.ceil() as usize]))
			.sum()
	};
	let (score, mut coarse) = (2 * shortest..=2 * longest)
		.map(|halves| halves as f32 / 2.0)
		.map(|period| (bar(period), period))
		.max_by(|a, b| a.0.total_cmp(&b.0))?;
	if score <= 0.0 {
		return None;
	}

	// A period and its double fit the same beats, so when it is close the faster one wins.
	if coarse / 2.0 >= shortest as f32 && bar(coarse / 2.0) >= NEARLY * score {
		coarse /= 2.0;
	}
	Some(refine(onsets, coarse))
}

/// The tempo bins resampled to one loudness every `RHYTHM_STEP`, scaled to the loudest
/// (PLAN §14f).
///
/// The loudest bin a step overlaps, so a kick inside a step is never averaged away, and a bin
/// longer than a step — mono at 44.1 kHz, where a bin is 11.6 ms — fills every step it covers
/// rather than leaving one empty between two that are not.
fn envelope(bins: &[f32], per_bin: f64) -> Vec<u8> {
	let loudest = bins
		.iter()
		.copied()
		.filter(|bin| bin.is_finite())
		.fold(0.0_f32, f32::max);
	let step = RHYTHM_STEP.as_secs_f64() / per_bin;
	let steps = (bins.len() as f64 / step).ceil() as usize;

	(0..steps)
		.map(|index| {
			let start = ((index as f64 * step) as usize).min(bins.len().saturating_sub(1));
			let end = (((index + 1) as f64 * step).ceil() as usize).clamp(start + 1, bins.len());
			let bin = bins[start..end].iter().copied().fold(0.0_f32, f32::max);
			if loudest > 0.0 {
				(bin / loudest * 255.0).round().clamp(0.0, 255.0) as u8
			} else {
				0
			}
		})
		.collect()
}

/// Where a bar starts, as an index into the rises: the first beat of the four-beat class whose
/// rises are the strongest (PLAN §14f).
///
/// In plain loudness, not the ratios the tempo is found in: as a ratio, a voice out of a silence
/// rises as hard as the kick, and the marks went to the voice (PLAN Q110).
///
/// Three steps. Where the beats fall is found by folding the whole track onto one beat and taking the
/// place where it rises hardest. Not the angle of the period's Fourier bin, which is an *average* of everything in the beat: a hat or a bass note
/// between two kicks pulls it off both, by a third of a beat on a real track (PLAN Q99). Which of
/// four beats starts a bar is then a vote: in most
/// music the bar's first beat is where the kick or the accent is, so the class of beats that
/// rises hardest is taken to be it. `ponytail:` a guess on music with no accent on its one —
/// the grid's beats are still right, and only the longer bar lines can sit a beat or three off.
/// A downbeat detector proper is the upgrade, if the bars are ever trusted for more than looks.
///
/// Last, the marks go back to where the attack starts. A kick can open on a click and be loudest
/// 28 ms later, which is late enough to hear when two tracks are lined up by it (PLAN Q111). The
/// click is soft, so it is looked for in the onsets, where a sound out of a quiet stands out.
fn downbeat(rises: &[f32], onsets: &[f32], period: f32, attack: usize) -> Option<f32> {
	let slots = period.round() as usize;
	let fold = |track: &[f32]| -> Vec<f32> {
		let mut folded = vec![0.0_f32; slots];
		for (index, value) in track.iter().enumerate() {
			let through = (index as f64 / f64::from(period)).fract();
			folded[(through * slots as f64) as usize % slots] += value;
		}
		// A slot with half of each neighbour, since a beat that falls between two bins is in both.
		(0..slots)
			.map(|slot| {
				folded[slot]
					+ (folded[(slot + slots - 1) % slots] + folded[(slot + 1) % slots]) / 2.0
			})
			.collect()
	};
	let loudness = fold(rises);
	let slot = (0..slots).max_by(|&a, &b| loudness[a].total_cmp(&loudness[b]))?;

	// The first peak on the way to the loudest place that is nearly as clear as the clearest.
	let onsets = fold(onsets);
	let before = |by: usize| onsets[(slot + 2 * slots - by) % slots];
	let least = onsets.iter().copied().fold(f32::INFINITY, f32::min);
	let most = (0..=attack).map(before).fold(least, f32::max);
	let back = (1..=attack)
		.rev()
		.find(|&by| {
			let here = before(by);
			here - least >= CLEAR * (most - least)
				&& here >= before(by - 1)
				&& here >= before(by + 1)
		})
		.unwrap_or(0);

	// The slot's middle: the period is not a whole number of bins, so a slot's rises are spread
	// evenly across it.
	let first = (slot as f32 + 0.5) / slots as f32 * period;

	// The strongest rise within a bin of each beat, summed per place in the bar. Within a bin,
	// because the grid is a straight line and a real track's beats wander a little off it.
	let near = |at: f32| {
		let middle = at.round() as isize;
		(middle - 1..=middle + 1)
			.filter_map(|index| usize::try_from(index).ok())
			.filter_map(|index| rises.get(index))
			.copied()
			.fold(f32::NEG_INFINITY, f32::max)
	};
	let mut votes = [0.0_f32; 4];
	let mut beat = 0;
	loop {
		let at = first + beat as f32 * period;
		if at as usize >= rises.len() {
			break;
		}
		votes[beat % 4] += near(at).max(0.0);
		beat += 1;
	}

	let (class, _) =
		votes
			.iter()
			.enumerate()
			.fold((0, f32::NEG_INFINITY), |best, (class, &vote)| {
				if vote > best.1 { (class, vote) } else { best }
			});
	let start = first + class as f32 * period - back as f32;
	Some(if start < 0.0 {
		start + 4.0 * period
	} else {
		start
	})
}

/// How many interleaved samples one chroma sample stands for (PLAN §14e).
///
/// A boxcar mean, which is a crude low-pass and a decimation in one: a 44.1 kHz stereo file
/// comes down to about 5 500 samples a second, keeping everything below ~2.7 kHz — where the
/// notes are — while the buffer a five-minute track holds shrinks from fifty megabytes to
/// three. Averaging the raw samples rather than their magnitudes is the difference from
/// `Tempo`'s bins: a key lives in the waveform itself, not in its loudness. The mean also
/// folds the channels into each other, the same rough mono mix the other accumulators make.
///
/// `ponytail:` a boxcar aliases what it does not remove — cymbals fold down over the notes as
/// broadband noise. The correlation below is robust to it; the upgrade is a real low-pass and
/// a real resampler, the day the detector is wrong in a way a listener notices.
const CHROMA_DECIM: u32 = 16;

/// One analysis frame, in decimated samples — about three seconds of a stereo file. Long
/// enough that every semitone asked about is many Goertzel bins from its neighbour, short
/// enough that a key change mid-track still leaves most frames voting for the two real keys.
const CHROMA_FRAME: usize = 4096;

/// C3, the bottom of the three octaves the detector listens to. Low enough to catch a
/// bassline, and the top — B5 — stays under the decimated Nyquist for every real file.
const C3_HZ: f64 = 130.812_782_650_299_3;

/// The key being worked out, in the same pass as the other three answers (PLAN §14e).
///
/// The fourth accumulator, and the one the `Scanner`'s promise was written for: a struct, a
/// field, a `push` and a `finish`. What it keeps is the *decimated waveform* — unlike `Fold`
/// and `Tempo` it needs the signal itself, because a key is which frequencies are in it.
/// Everything expensive happens in `finish`, on a buffer a sixteenth the size of the file.
#[derive(Debug, Default)]
struct Chroma {
	samples: Vec<f32>,
	/// The decimation window being filled: the sum of the raw samples in it, and how many.
	current: f32,
	filled: u32,
}

impl Chroma {
	/// Add one decoded sample, the same one the other three accumulators are given.
	///
	/// A `NaN` is skipped rather than averaged in, for the usual reason: one bad sample from
	/// a decoder must not poison a window, a frame, and then every correlation.
	pub fn push(&mut self, sample: f32) {
		if sample.is_finite() {
			self.current += sample;
		}
		self.filled += 1;

		if self.filled == CHROMA_DECIM {
			self.samples.push(self.current / CHROMA_DECIM as f32);
			self.current = 0.0;
			self.filled = 0;
		}
	}

	/// The key, or `None` when the file has none to give: silence, or a recording shorter
	/// than one analysis frame.
	///
	/// The textbook Krumhansl–Schmuckler detector: total how much of each of the twelve pitch
	/// classes the file holds, then ask which of the twenty-four key profiles those totals
	/// fit best. The totals come from a Goertzel bin per note over three octaves per frame —
	/// thirty-six named frequencies, which is far cheaper than a transform that answers for
	/// two thousand unnamed ones.
	pub fn finish(self, rate: u32, channels: u16) -> Option<Key> {
		let per_second = f64::from(rate) * f64::from(channels) / f64::from(CHROMA_DECIM);
		if per_second <= 0.0 {
			return None;
		}

		// The window, once: a Hann keeps each note from leaking into its neighbours, and a
		// cosine per sample per frame would be most of the cost of this whole function.
		let hann: Vec<f32> = (0..CHROMA_FRAME)
			.map(|index| {
				let turn = std::f64::consts::TAU * index as f64 / CHROMA_FRAME as f64;
				(0.5 - 0.5 * turn.cos()) as f32
			})
			.collect();

		let mut chroma = [0.0_f64; 12];
		let mut scratch = vec![0.0_f32; CHROMA_FRAME];
		// The whole frames only, and `as_chunks` says so in the type: a partly-filled tail
		// would be quieter through no fault of the music, the same reason `Tempo` drops its
		// last bin.
		for frame in self.samples.as_chunks::<CHROMA_FRAME>().0 {
			// The frame's own mean off first, so a DC offset does not leak into every bin.
			let mean = frame.iter().sum::<f32>() / CHROMA_FRAME as f32;
			for (out, (sample, window)) in scratch.iter_mut().zip(frame.iter().zip(&hann)) {
				*out = (sample - mean) * window;
			}

			for semitone in 0..36usize {
				let frequency = C3_HZ * (semitone as f64 / 12.0).exp2();
				// Nothing near or past Nyquist: a low-rate stream loses its top octave
				// rather than reading an alias as a note.
				if frequency > 0.45 * per_second {
					break;
				}
				// The magnitude rather than the power, so one loud pad does not outvote
				// every melody note that ever sounded.
				chroma[semitone % 12] += goertzel(&scratch, frequency / per_second).sqrt();
			}
		}

		key_of(&chroma)
	}
}

/// The power of one frequency in a frame — one bin of a Fourier transform, evaluated alone.
///
/// `f64` state for the same reason `strength` turns its phasor in `f64`: four thousand
/// multiply-accumulates per call is exactly where `f32` starts to drift.
fn goertzel(samples: &[f32], normalized: f64) -> f64 {
	let coeff = 2.0 * (std::f64::consts::TAU * normalized).cos();
	let (mut behind, mut before) = (0.0_f64, 0.0_f64);
	for sample in samples {
		let now = f64::from(*sample) + coeff * behind - before;
		before = behind;
		behind = now;
	}
	(behind * behind + before * before - coeff * behind * before).max(0.0)
}

/// Krumhansl's two key profiles: how strongly each scale degree is heard as belonging to a
/// key, measured on listeners (Krumhansl & Kessler, 1982). Index 0 is the tonic.
const MAJOR: [f64; 12] = [
	6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR: [f64; 12] = [
	6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// The key whose profile the twelve totals fit best, at any rotation — or `None` for totals
/// with nothing in them to fit.
fn key_of(chroma: &[f64; 12]) -> Option<Key> {
	let mut best: Option<(f64, Key)> = None;
	for root in 0..12u8 {
		for (minor, profile) in [(false, &MAJOR), (true, &MINOR)] {
			let score = pearson(chroma, profile, root)?;
			if best.is_none_or(|(top, _)| score > top) {
				best = Some((score, Key { root, minor }));
			}
		}
	}
	best.map(|(_, key)| key)
}

/// Pearson correlation between the chroma totals and a profile rotated to put its tonic on
/// `root`. `None` when the totals have no variance to correlate: digital silence's twelve
/// identical zeros must have no key, rather than whichever one a tie-break happens to pick.
fn pearson(chroma: &[f64; 12], profile: &[f64; 12], root: u8) -> Option<f64> {
	let chroma_mean = chroma.iter().sum::<f64>() / 12.0;
	let profile_mean = profile.iter().sum::<f64>() / 12.0;

	let (mut covariance, mut chroma_var, mut profile_var) = (0.0, 0.0, 0.0);
	for degree in 0..12 {
		let heard = chroma[(usize::from(root) + degree) % 12] - chroma_mean;
		let expected = profile[degree] - profile_mean;
		covariance += heard * expected;
		chroma_var += heard * heard;
		profile_var += expected * expected;
	}

	(chroma_var > 0.0).then(|| covariance / (chroma_var * profile_var).sqrt())
}

/// One decode's worth of accumulation: push every sample in, get a `Scan` out (Q46).
///
/// The four accumulators above are identical in shape — `Default`, `push`, `finish` — and were
/// never independent: they are four answers to the one expensive question, which is "what is in
/// this file", and the expensive part is the decode they share. Driving them separately meant the
/// caller had to know how many there were, which of them need the sample rate and the channel
/// count and which do not, and that all of them must be fed *every* sample or their
/// answers stop meaning anything about the same audio.
///
/// So the drive loop lives here, once, instead of in `audio::scan` and again in each of the three
/// test modules. The three stay separate types behind it, and their tests still reach them one at
/// a time — a seam inside a module is still a seam; it is just not part of what the module
/// promises.
///
/// Adding a fourth fact is now a struct, a field, a `push` and a `finish` — all of them in this
/// file, and none of them anywhere else.
#[derive(Debug, Default)]
pub struct Scanner {
	fold: Fold,
	edges: Edges,
	tempo: Tempo,
	chroma: Chroma,
}

impl Scanner {
	/// One decoded sample, to all four.
	///
	/// Every sample, in order, with nothing skipped: `Fold` counts them to know how wide a
	/// column is, `Edges` counts them to know where the music starts, and `Tempo` and `Chroma`
	/// count them to know how long their windows are. A sample given to three of the four
	/// would put the fourth's answer out by however many it missed.
	pub fn push(&mut self, sample: f32) {
		self.fold.push(sample);
		self.edges.push(sample);
		self.tempo.push(sample);
		self.chroma.push(sample);
	}

	/// The four answers, given the format the samples arrived in.
	///
	/// The rate and the channel count are asked for here rather than at the start because only
	/// the accumulators that report *times and frequencies* need them — and asking once, at the
	/// end, is what keeps `push` a function of one argument.
	pub fn finish(self, rate: u32, channels: u16) -> Scan {
		let (tempo, rhythm) = self.tempo.finish(rate, channels);
		Scan {
			peaks: self.fold.finish(),
			trim: self.edges.finish(rate, channels),
			tempo,
			key: self.chroma.finish(rate, channels),
			rhythm,
		}
	}
}

/// The loudness envelope turned into a track of *onsets*: how much louder each bin is than the
/// one before it, and nothing at all when it is quieter.
///
/// Three things happen here and each earns its line. The logarithm is what makes a beat in a
/// quiet passage weigh the same as one in a loud passage — an ear hears ratios, and an amplitude
/// difference would let the loudest thirty seconds of a track decide its tempo. The `max(0.0)`
/// keeps only the rises, because a note starting is a beat and a note ending is not. And the mean
/// is taken back off so that what is left is a train of spikes around zero: without that, every
/// comparison below would be dominated by the constant the spikes sit on rather than by where
/// they are.
fn onsets(bins: &[f32]) -> Vec<f32> {
	let mut rises: Vec<f32> = bins
		.windows(2)
		.map(|pair| ((pair[1] + QUIET).ln() - (pair[0] + QUIET).ln()).max(0.0))
		.collect();

	if rises.is_empty() {
		return rises;
	}

	let mean = rises.iter().sum::<f32>() / rises.len() as f32;
	for rise in &mut rises {
		*rise -= mean;
	}
	rises
}

/// How much louder each bin is than the one before it, as it is, and nothing when it is quieter.
fn rises(bins: &[f32]) -> Vec<f32> {
	bins.windows(2)
		.map(|pair| (pair[1] - pair[0]).max(0.0))
		.collect()
}

/// How well the onset track agrees with itself `lag` bins later — the number the coarse pass
/// adds up over a bar, and the sense in which a file "has" a tempo at all.
///
/// Deliberately **not** divided by the number of terms in the sum. The shorter the lag the more
/// terms there are, so a lag and its double are not weighed equally — the double is worth
/// slightly less, and that is what settles a tie in favour of the faster tempo rather than
/// leaving it to the last bit of a float.
fn agreement(onsets: &[f32], lag: usize) -> f32 {
	if lag == 0 || lag >= onsets.len() {
		return 0.0;
	}

	let sum: f32 = onsets
		.iter()
		.zip(&onsets[lag..])
		.map(|(early, late)| early * late)
		.sum();

	sum / onsets.len() as f32
}

/// How many harmonics of a period `strength` listens to: the beat, and its half, third and
/// quarter.
const HARMONICS: u8 = 4;

/// How much of the onset track beats at exactly this period — its bin of a Fourier transform
/// and those of its harmonics, evaluated at a few frequencies instead of all of them.
///
/// This is what the second decimal is made of, and the reason the refining pass is not simply
/// `agreement` at a fractional lag. A lag that falls between two bins has to be read by
/// interpolating them, and a straight line between two samples has its maximum at one end or the
/// other — so a correlation refined that way quietly snaps back to whole bins, which at 128 BPM is
/// three BPM wide. A rotating phasor has no such steps: it is smooth in the period, so the peak
/// can sit anywhere between two bins, and every beat in the track pulls on where it sits.
///
/// The harmonics are for the track whose period came out as *two* beats, as one whose every other
/// beat is the stronger can. Nothing turns once every two
/// beats, so the period's own bin holds only noise and its peak is wherever the noise is — up to
/// half a BPM out, and marks that drift off the music. Its half is the beat itself.
fn strength(onsets: &[f32], period: f32) -> f64 {
	(1..=HARMONICS)
		.map(|harmonic| fourier(onsets, period / f32::from(harmonic)))
		.sum()
}

/// The size of one Fourier bin of the onset track.
///
/// The phasor is turned by one complex multiplication per bin rather than a `cos` and a `sin`,
/// which is what makes a thousand candidates over a ten-minute track affordable. `f64` for the
/// turning, because a hundred thousand multiplications of a unit vector by itself is exactly the
/// place where `f32` drifts off the unit circle.
fn fourier(onsets: &[f32], period: f32) -> f64 {
	if period <= 1.0 {
		return 0.0;
	}

	let angle = -std::f64::consts::TAU / f64::from(period);
	let (turn_cos, turn_sin) = (angle.cos(), angle.sin());
	let (mut phase_cos, mut phase_sin) = (1.0_f64, 0.0_f64);
	let (mut real, mut imaginary) = (0.0_f64, 0.0_f64);

	for onset in onsets {
		let onset = f64::from(*onset);
		real += onset * phase_cos;
		imaginary += onset * phase_sin;

		let turned = phase_cos * turn_cos - phase_sin * turn_sin;
		phase_sin = phase_cos * turn_sin + phase_sin * turn_cos;
		phase_cos = turned;
	}

	real.hypot(imaginary)
}

/// The period to a two-thousandth of a bin, starting from the half bin the coarse pass found.
///
/// Two narrowing passes rather than one fine sweep, which at the last step would be four thousand
/// candidates, each of them a run over the whole onset track. The first pass steps by a 128th of
/// a bin because that is how narrow a five-minute track's peak gets at the fourth harmonic: a
/// coarser one steps over it. What is left is under a hundredth of a beat from end to end of it.
fn refine(onsets: &[f32], coarse: f32) -> f32 {
	let mut period = coarse;
	let mut span = 1.0;

	for steps in [128_i16, 16] {
		let step = span / f32::from(steps);
		let mut best = (f64::NEG_INFINITY, period);

		for offset in -steps..=steps {
			let candidate = period + f32::from(offset) * step;
			let score = strength(onsets, candidate);
			if score > best.0 {
				best = (score, candidate);
			}
		}

		period = best.1;
		span = step;
	}

	period
}

/// The amplitude to draw at one of `columns` pixel columns.
///
/// A scan's length has nothing to do with the width of the panel it is drawn in, so the
/// two are matched here rather than at either end: a wide widget repeats a scan column
/// across several pixels, a narrow one takes the **maximum** over the range it covers.
///
/// Maximum, not average. Averaging a waveform down to a few hundred pixels flattens
/// precisely the transients the display exists to show — a kick drum becomes a bump.
pub fn column_peak(peaks: &[f32], column: usize, columns: usize) -> f32 {
	if peaks.is_empty() || columns == 0 {
		return 0.0;
	}

	// Clamped rather than trusted: `columns` comes from a widget's measured width and
	// `column` from a loop over it, and a slice out of range is a panic in a draw call.
	let start = (column * peaks.len() / columns).min(peaks.len() - 1);
	let end = ((column + 1) * peaks.len() / columns)
		.max(start + 1)
		.min(peaks.len());

	peaks[start..end].iter().copied().fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Fold a whole slice, the way `audio::peaks` folds a whole file.
	fn scan(samples: &[f32]) -> Vec<f32> {
		let mut fold = Fold::default();
		for sample in samples {
			fold.push(*sample);
		}
		fold.finish()
	}

	#[test]
	fn a_short_file_keeps_every_sample_it_has() {
		// Arrange / Act / Assert: below `MAX_COLUMNS` nothing is folded at all, and the
		// sign is dropped because a waveform is an envelope.
		assert_eq!(scan(&[0.5, -1.0, 0.25]), vec![0.5, 1.0, 0.25]);
	}

	#[test]
	fn a_scan_stays_bounded_however_long_the_file_is() {
		// Arrange: a million samples is a few seconds of audio, and already 500× more than
		// the array is allowed to hold.
		let samples: Vec<f32> = (0..1_000_000).map(|n| (n % 100) as f32 / 100.0).collect();

		// Act
		let peaks = scan(&samples);

		// Assert: between a half-full and a full array, whatever the input length — this is
		// the whole point of the halving, and what keeps a `Message` cheap to clone.
		assert!(
			(MAX_COLUMNS / 2..=MAX_COLUMNS).contains(&peaks.len()),
			"{} columns",
			peaks.len()
		);
	}

	#[test]
	fn folding_never_loses_the_loudest_sample() {
		// Arrange: quiet everywhere but one spike, placed late so it survives several
		// halvings rather than none.
		let mut samples = vec![0.1_f32; 500_000];
		samples[400_000] = 0.93;

		// Act
		let peaks = scan(&samples);

		// Assert: the maximum, not an average, is what a halving keeps.
		let loudest = peaks.iter().copied().fold(0.0, f32::max);
		assert_eq!(loudest, 0.93);
	}

	#[test]
	fn a_not_a_number_sample_does_not_poison_its_column() {
		// Arrange / Act: NaN cannot arrive from JSON but can from arithmetic in a decoder,
		// and one bad sample must not blank a column.
		let peaks = scan(&[0.4, f32::NAN, 0.2]);

		// Assert
		assert_eq!(peaks, vec![0.4, 0.0, 0.2]);
	}

	/// Push a whole slice through `Edges`, the way `audio::scan` pushes a whole file.
	fn edges(samples: &[f32], rate: u32, channels: u16) -> Option<Trim> {
		let mut edges = Edges::default();
		for sample in samples {
			edges.push(*sample);
		}
		edges.finish(rate, channels)
	}

	#[test]
	fn the_music_starts_after_the_leader_and_stops_before_the_run_out() {
		// Arrange: a tenth of a second of digital silence, two tenths of music, a tenth of
		// silence again — at a rate that makes the answer readable.
		let mut samples = vec![0.0_f32; 400];
		samples[100..300].fill(0.8);

		// Act
		let trim = edges(&samples, 1_000, 1).expect("a file with music in it");

		// Assert: exactly, because the whole reason this is measured per sample rather than
		// per waveform column is that a sixth of a second either way is audible (PLAN §14c).
		assert_eq!(trim.start, Duration::from_millis(100));
		assert_eq!(trim.end, Duration::from_millis(300));
	}

	#[test]
	fn a_channel_is_not_a_second() {
		// Arrange / Act: the same samples read as stereo, where the decoder interleaves two
		// channels into every frame — so the file is half as long as its sample count says.
		let mut samples = vec![0.0_f32; 400];
		samples[100..300].fill(0.8);

		// Assert: getting this wrong is a trim that lands twice as far in as the music does,
		// which on a handover means the next track starts halfway through its first verse.
		let trim = edges(&samples, 1_000, 2).expect("a file with music in it");
		assert_eq!(trim.start, Duration::from_millis(50));
		assert_eq!(trim.end, Duration::from_millis(150));
	}

	#[test]
	fn the_playing_time_is_what_is_left_between_the_edges() {
		// Arrange: a track with four seconds of leader and two of run-out.
		let mut samples = vec![0.0_f32; 12_000];
		samples[4_000..10_000].fill(0.8);

		// Act / Assert: six seconds of music in a twelve-second file, and it is arithmetic on
		// the two numbers already in the store rather than a third one written beside them.
		let trim = edges(&samples, 1_000, 1).expect("a file with music in it");
		assert_eq!(trim.music(), Duration::from_secs(6));

		// Edges the wrong way round cannot happen — `end` is one past the last loud sample —
		// but this draws a column, so it gives a `0:00` rather than a panic if they ever are.
		assert_eq!(
			Trim {
				start: Duration::from_secs(9),
				end: Duration::from_secs(1),
			}
			.music(),
			Duration::ZERO
		);
	}

	#[test]
	fn a_file_with_no_music_in_it_has_no_edges() {
		// Arrange / Act / Assert: silence, and near-silence under the threshold. `None` is an
		// answer rather than a failure — it is what stops a track of pure silence being
		// trimmed away to nothing.
		assert_eq!(edges(&[0.0; 100], 1_000, 1), None, "digital silence");
		assert_eq!(edges(&[0.0005; 100], 1_000, 1), None, "under the threshold");
		assert_eq!(edges(&[], 1_000, 1), None, "no samples at all");

		// And a `NaN` is silence, the same answer `Fold` gives it: a decoder that emits one
		// must not make a file's music appear to start there.
		assert_eq!(edges(&[f32::NAN; 100], 1_000, 1), None, "not a number");
	}

	#[test]
	fn one_loud_sample_is_enough_to_be_the_edge() {
		// Arrange / Act: a click in the leader, which is what a rip of a scratched record
		// puts there.
		let mut samples = vec![0.0_f32; 400];
		samples[10] = 0.9;
		samples[200] = 0.9;

		// Assert: the click wins, and it is the ceiling named on `SILENCE` — no hold time, so
		// a lone tick before the music reads as the start of it. A file that trims wrongly is
		// a file to re-scan after the threshold moves, which is what the button is for.
		let trim = edges(&samples, 1_000, 1).expect("a file with a click in it");
		assert_eq!(trim.start, Duration::from_millis(10));
	}

	/// A click track at a given tempo: a ten-millisecond decaying tick on every beat and digital
	/// silence between them. The beats are placed at the *rounded* multiples of a fractional
	/// period, so the average tempo really is the one asked for rather than the one an integer
	/// number of samples per beat would round it to.
	fn clicks(bpm: f32, seconds: f32, rate: u32) -> Vec<f32> {
		let total = (seconds * rate as f32) as usize;
		let period = 60.0 / bpm * rate as f32;
		let tick = rate as usize / 100;
		let mut samples = vec![0.0_f32; total];

		for beat in 0.. {
			let at = (beat as f32 * period).round() as usize;
			if at >= total {
				break;
			}
			for step in 0..tick {
				if let Some(sample) = samples.get_mut(at + step) {
					*sample = 0.8 * (1.0 - step as f32 / tick as f32);
				}
			}
		}

		samples
	}

	/// Push a whole slice through `Tempo`, the way `audio::scan` pushes a whole file.
	fn tempo(samples: &[f32], rate: u32, channels: u16) -> Option<f32> {
		rhythm(samples, rate, channels).0
	}

	/// A pure tone, for building keys out of the notes that spell them.
	fn tone(frequency: f32, seconds: f32, rate: u32) -> Vec<f32> {
		let count = (seconds * rate as f32) as usize;
		(0..count)
			.map(|n| 0.5 * (std::f32::consts::TAU * frequency * n as f32 / rate as f32).sin())
			.collect()
	}

	/// Drive `Chroma` alone, the way `tempo` above drives `Tempo`: a seam inside the module.
	fn key(samples: &[f32], rate: u32, channels: u16) -> Option<Key> {
		let mut chroma = Chroma::default();
		for sample in samples {
			chroma.push(*sample);
		}
		chroma.finish(rate, channels)
	}

	#[test]
	fn a_scale_reads_back_as_its_key() {
		// Arrange: the C major triad first and the tonic held longest — the emphasis the
		// profile was measured on. 22.05 kHz mono keeps the fixture and the Goertzel passes
		// small, and twelve seconds is four whole analysis frames: `chunks_exact` drops the
		// tail, so a fixture must not keep its point after the last full frame.
		const RATE: u32 = 22_050;
		let mut samples = Vec::new();
		for (frequency, seconds) in [
			(261.63, 2.0), // C4, the tonic
			(329.63, 1.5), // E4
			(392.00, 1.5), // G4, the dominant
			(293.66, 1.0), // D4
			(349.23, 1.0), // F4
			(440.00, 1.0), // A4
			(493.88, 1.0), // B4
			(523.25, 3.0), // C5, home again
		] {
			samples.extend(tone(frequency, seconds, RATE));
		}

		// Act / Assert
		assert_eq!(
			key(&samples, RATE, 1),
			Some(Key {
				root: 0,
				minor: false
			}),
			"C major"
		);
	}

	#[test]
	fn a_minor_third_turns_the_same_tonic_minor() {
		// Arrange: A harmonic minor, weighted the same way — the C natural against A is what
		// separates this from A major, and the G♯ from C major's own scale.
		const RATE: u32 = 22_050;
		let mut samples = Vec::new();
		for (frequency, seconds) in [
			(220.00, 2.0), // A3, the tonic
			(246.94, 1.0), // B3
			(261.63, 1.5), // C4, the minor third
			(293.66, 1.0), // D4
			(329.63, 1.5), // E4, the dominant
			(349.23, 1.0), // F4
			(415.30, 1.0), // G♯4, the leading tone
			(440.00, 2.0), // A4, home again
		] {
			samples.extend(tone(frequency, seconds, RATE));
		}

		// Act / Assert
		assert_eq!(
			key(&samples, RATE, 1),
			Some(Key {
				root: 9,
				minor: true
			}),
			"A minor"
		);
	}

	#[test]
	fn a_file_with_nothing_to_sound_has_no_key() {
		// Arrange / Act / Assert: digital silence correlates with nothing, and a recording
		// shorter than one analysis frame has nothing to total. Both are `None` rather than
		// whichever key a tie-break would pick.
		assert_eq!(key(&[0.0; 441_000], 44_100, 1), None, "digital silence");
		assert_eq!(
			key(&tone(440.0, 0.5, 22_050), 22_050, 1),
			None,
			"shorter than a frame"
		);
		assert_eq!(key(&tone(440.0, 10.0, 22_050), 0, 1), None, "no rate");
	}

	#[test]
	fn a_key_prints_as_its_tonic_with_an_m_for_minor() {
		// Arrange / Act / Assert: sharps only — one spelling per pitch class.
		let a_minor = Key {
			root: 9,
			minor: true,
		};
		let f_sharp = Key {
			root: 6,
			minor: false,
		};
		assert_eq!(a_minor.label(), "Am");
		assert_eq!(f_sharp.label(), "F♯");
	}

	#[test]
	fn a_click_track_reads_back_the_tempo_it_was_built_at() {
		// Arrange / Act / Assert: three tempi across the range, each to a fiftieth of a BPM —
		// which is what makes the second decimal worth printing (PLAN §14d). A bin is 11.6 ms
		// here, so a beat is 43 of them at 128 and this is a *two-thousandth* of a bin: the
		// precision comes from the phasor turning over the whole track, not from the bins.
		for asked in [100.0, 128.0, 174.0] {
			let found = tempo(&clicks(asked, 20.0, 44_100), 44_100, 1)
				.unwrap_or_else(|| panic!("{asked} BPM of clicks has a tempo"));
			assert!(
				(found - asked).abs() < 0.02,
				"{asked} BPM read back as {found}"
			);
		}

		// And 174 is the interesting one: 87 is inside the range too and fits every other click
		// exactly as well. The faster reading wins because the comparison is not divided by the
		// number of beats it had to work with (PLAN §14d) — the answer the manual editor then
		// exists to overrule.
	}

	#[test]
	fn a_channel_is_not_a_beat_either() {
		// Arrange: the same click track read as stereo, where every frame is two samples — so
		// the file is half as long and the beats are twice as often as the count alone says.
		let samples = clicks(128.0, 20.0, 44_100);

		// Act / Assert: getting this wrong is a tempo out by a factor of two, which is the one
		// mistake a detector is not allowed to make quietly.
		let found = tempo(&samples, 22_050, 2).expect("a click track has a tempo");
		assert!((found - 128.0).abs() < 0.1, "read back as {found}");
	}

	#[test]
	fn a_file_with_nothing_to_count_has_no_tempo() {
		// Arrange / Act / Assert: silence has no onsets at all, and a `None` here is what puts a
		// `--` in the column rather than a number somebody would act on.
		assert_eq!(tempo(&[0.0; 441_000], 44_100, 1), None, "digital silence");

		// Too short to hold two of the slowest beats it is asked about: under two seconds, where
		// 65 BPM is nearly one beat a second. An answer from that would be a guess.
		assert_eq!(
			tempo(&clicks(128.0, 1.0, 44_100), 44_100, 1),
			None,
			"a snippet"
		);

		// And a rate the decoder would not answer for, which divides the whole thing by nothing.
		assert_eq!(tempo(&clicks(128.0, 20.0, 44_100), 0, 1), None, "no rate");

		// A decoder emitting `NaN` must not invent onsets: the samples are skipped, so this is
		// the silence it actually is rather than a tempo read off arithmetic.
		assert_eq!(tempo(&[f32::NAN; 441_000], 44_100, 1), None, "not a number");
	}

	/// Push a whole slice through `Tempo` for everything it finds, not only the tempo.
	fn rhythm(samples: &[f32], rate: u32, channels: u16) -> (Option<f32>, Rhythm) {
		let mut tempo = Tempo::default();
		for sample in samples {
			tempo.push(*sample);
		}
		tempo.finish(rate, channels)
	}

	/// How far `time` sits from the nearest beat of a grid starting at `first`, in seconds.
	fn off_grid(time: Duration, first: f64, period: f64) -> f64 {
		let beats = (time.as_secs_f64() - first) / period;
		(beats - beats.round()).abs() * period
	}

	#[test]
	fn the_downbeat_lands_on_a_beat_wherever_the_first_one_is() {
		// Arrange: 128 BPM of clicks starting a quarter of a second in, as a track with a short
		// leader does — so a grid that assumed the file starts on a beat would be off by 0.25 s.
		const RATE: u32 = 44_100;
		let mut samples = vec![0.0; RATE as usize / 4];
		samples.extend(clicks(128.0, 20.0, RATE));

		// Act
		let (_, found) = rhythm(&samples, RATE, 1);

		// Assert: on one of the clicks, to within a bin — 11.6 ms here, under a sixteenth of a
		// beat, which is what an eye lining two kicks up can tell apart.
		let downbeat = found.downbeat.expect("a click track has a downbeat");
		let error = off_grid(downbeat, 0.25, 60.0 / 128.0);
		assert!(error < 0.012, "{downbeat:?} is {error:.4} s off the clicks");
	}

	/// Twenty seconds of a rhythm over a quiet floor: a click at each of `hits` — how many beats
	/// in, and how loud — repeated every two beats.
	fn pattern(bpm: f32, rate: u32, hits: &[(f32, f32)]) -> Vec<f32> {
		let beat = 60.0 / bpm * rate as f32;
		let tick = rate as usize / 100;
		let mut samples = vec![0.05_f32; 20 * rate as usize];
		for pair in 0..(20.0 * bpm / 120.0) as usize {
			for &(at, loud) in hits {
				let start = ((2.0 * pair as f32 + at) * beat).round() as usize;
				for (step, sample) in samples.iter_mut().skip(start).take(tick).enumerate() {
					*sample = loud * (1.0 - step as f32 / tick as f32) + 0.05;
				}
			}
		}
		samples
	}

	#[test]
	fn a_hat_between_two_kicks_does_not_pull_the_beat_off_them() {
		// Arrange: 128 BPM of kicks, each followed by a softer hat two thirds of a beat later —
		// what every track with more than a kick in it does to an average of the beat (Q99).
		const RATE: u32 = 44_100;
		let kicks_and_hats = [(0.0, 0.8), (2.0 / 3.0, 0.4), (1.0, 0.8), (5.0 / 3.0, 0.4)];

		// Act
		let (_, found) = rhythm(&pattern(128.0, RATE, &kicks_and_hats), RATE, 1);

		// Assert: on the kick to within a bin, not somewhere between it and the hat.
		let downbeat = found.downbeat.expect("kicks have a downbeat");
		let error = off_grid(downbeat, 0.0, 60.0 / 128.0);
		assert!(error < 0.012, "{downbeat:?} is {error:.4} s off the kicks");
	}

	#[test]
	fn a_beat_that_falls_between_two_bins_is_found() {
		// Arrange / Act / Assert: at 130 BPM in the bins of a 44.1 kHz stereo file a beat is 79.5
		// of them, and at 100 BPM in a 48 kHz one it is 112.5: no whole lag fits either (Q110).
		for (asked, rate) in [(130.0, 88_200), (100.0, 96_000)] {
			let found = tempo(&clicks(asked, 20.0, rate), rate, 1).expect("clicks have a tempo");
			assert!((found - asked).abs() < 0.02, "{asked} read back as {found}");
		}
	}

	#[test]
	fn a_sound_out_of_silence_does_not_outweigh_the_kick() {
		// Arrange: 120 BPM, each kick out of a bass that is already loud, then a silence and a soft
		// sound out of it: a far bigger rise as a ratio, and a far smaller one to an ear (Q110).
		const RATE: u32 = 44_100;
		let samples: Vec<f32> = (0..20 * RATE)
			.map(|sample| match (sample as f32 / RATE as f32 * 2.0).fract() {
				through if through < 0.3 => 0.9,
				through if through < 0.6 => 0.0,
				through if through < 0.7 => 0.1,
				_ => 0.3,
			})
			.collect();

		// Act
		let (_, found) = rhythm(&samples, RATE, 1);

		// Assert
		let downbeat = found.downbeat.expect("kicks have a downbeat");
		let error = off_grid(downbeat, 0.0, 0.5);
		assert!(error < 0.012, "{downbeat:?} is {error:.4} s off the kicks");
	}

	#[test]
	fn the_beat_is_where_the_kick_starts_and_not_where_it_is_loudest() {
		// Arrange: 120 BPM of kicks that open on a soft click and are loudest 25 ms later, in the
		// bins of a 44.1 kHz stereo file (Q111).
		const RATE: u32 = 88_200;
		let samples: Vec<f32> = (0..20 * RATE)
			.map(|sample| match (sample as f32 / RATE as f32 * 2.0).fract() {
				through if through < 0.05 => 0.15,
				through if through < 0.3 => 0.9,
				_ => 0.01,
			})
			.collect();

		// Act
		let (_, found) = rhythm(&samples, RATE, 1);

		// Assert
		let downbeat = found.downbeat.expect("kicks have a downbeat");
		let error = off_grid(downbeat, 0.0, 0.5);
		assert!(error < 0.012, "{downbeat:?} is {error:.4} s off the click");
	}

	#[test]
	fn a_dotted_rhythm_is_counted_in_beats() {
		// Arrange: hits three quarters of a beat apart among the beats. At 121.124 BPM that spacing is
		// exactly 32 bins where the beat is 42.67, so one beat's agreement alone says 161 BPM (Q99).
		const RATE: u32 = 44_100;
		let dotted = [(0.0, 0.8), (0.75, 0.8), (1.0, 0.8), (1.5, 0.8)];

		// Act
		let found = tempo(&pattern(121.124, RATE, &dotted), RATE, 1).expect("it has a tempo");

		// Assert
		assert!((found - 121.124).abs() < 0.05, "read back as {found}");
	}

	#[test]
	fn the_downbeat_is_the_accented_beat_of_four() {
		// Arrange: 120 BPM, every fourth click louder starting from the *second* — so the bar
		// starts half a second in, and the first click of the file is a fourth beat.
		const RATE: u32 = 44_100;
		const BPM: f32 = 120.0;
		let mut samples = clicks(BPM, 20.0, RATE);
		let period = 60.0 / BPM * RATE as f32;
		for beat in 0.. {
			let at = (beat as f32 * period).round() as usize;
			if at >= samples.len() {
				break;
			}
			// The click is 0.8 at its loudest; the others go down to a third of it.
			if beat % 4 != 1 {
				for sample in samples.iter_mut().skip(at).take(RATE as usize / 100) {
					*sample *= 0.3;
				}
			}
		}

		// Act
		let (_, found) = rhythm(&samples, RATE, 1);

		// Assert: on the accented grid — half a second plus whole bars of two seconds.
		let downbeat = found
			.downbeat
			.expect("an accented click track has a downbeat");
		let error = off_grid(downbeat, 0.5, 2.0);
		assert!(error < 0.012, "{downbeat:?} is {error:.4} s off the bar");
	}

	#[test]
	fn the_envelope_is_one_loudness_every_step_scaled_to_the_loudest() {
		// Arrange: one second of silence, then one second at half scale and one at full — mono at
		// 44.1 kHz, where a tempo bin is 11.6 ms and so *longer* than a step: the steps it covers
		// must repeat it rather than leave holes.
		const RATE: u32 = 44_100;
		let mut samples = vec![0.0; RATE as usize];
		samples.extend(vec![0.5; RATE as usize]);
		samples.extend(vec![1.0; RATE as usize]);

		// Act
		let (_, found) = rhythm(&samples, RATE, 1);
		let envelope = found.envelope;

		// Assert: three seconds of steps, give or take the partial bin dropped at the end.
		let steps = (3.0 / RHYTHM_STEP.as_secs_f64()) as usize;
		assert!(
			envelope.len().abs_diff(steps) <= 2,
			"{} steps for three seconds",
			envelope.len()
		);
		// Silent, half, full — read in the middle of each second, away from the edges.
		let at = |second: f64| envelope[(second / RHYTHM_STEP.as_secs_f64()) as usize];
		assert_eq!(at(0.5), 0, "silence");
		assert!(at(1.5).abs_diff(128) <= 1, "half scale read {}", at(1.5));
		assert_eq!(at(2.5), 255, "the loudest");
	}

	#[test]
	fn a_file_with_no_tempo_has_an_envelope_and_no_downbeat() {
		// Arrange / Act: two seconds of one held level — loud, and with nothing to count.
		let (tempo, found) = rhythm(&[0.5; 88_200], 44_100, 1);

		// Assert: the band can still draw it; it just has no grid to draw over it.
		assert_eq!(tempo, None);
		assert_eq!(found.downbeat, None);
		assert!(!found.envelope.is_empty());
	}

	#[test]
	fn a_narrow_widget_takes_the_peak_of_the_range_it_covers() {
		// Arrange: four scan columns drawn in two pixels.
		let peaks = [0.1, 0.8, 0.3, 0.2];

		// Act / Assert: the loud one survives being squeezed, which averaging would lose.
		assert_eq!(column_peak(&peaks, 0, 2), 0.8);
		assert_eq!(column_peak(&peaks, 1, 2), 0.3);
	}

	#[test]
	fn a_wide_widget_repeats_a_scan_column_across_pixels() {
		// Arrange: two scan columns drawn in four pixels.
		let peaks = [0.25, 0.75];

		// Act / Assert
		let drawn: Vec<f32> = (0..4)
			.map(|column| column_peak(&peaks, column, 4))
			.collect();
		assert_eq!(drawn, vec![0.25, 0.25, 0.75, 0.75]);
	}

	#[test]
	fn every_column_of_every_width_is_in_range() {
		// Arrange: the guard that matters, because the caller is a `draw` and a slice out
		// of range there is a panic mid-frame.
		let peaks = [0.1, 0.2, 0.3, 0.4, 0.5];

		// Act / Assert: including a widget wider and narrower than the scan, and a column
		// past the end of its own width.
		for columns in [0, 1, 3, 5, 9, 400] {
			for column in 0..=columns + 1 {
				let value = column_peak(&peaks, column, columns);
				assert!(
					(0.0..=0.5).contains(&value),
					"{column} of {columns} gave {value}"
				);
			}
		}
	}

	#[test]
	fn a_scan_that_has_not_landed_yet_draws_as_silence() {
		// Arrange / Act / Assert: the state a player is in for the seconds a long track
		// takes to scan. Zero, not a panic and not a divide by nothing.
		assert_eq!(column_peak(&[], 0, 400), 0.0);
	}
}
