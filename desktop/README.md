# clecta — desktop

Two players, a mixer between them, and a file browser below. See [PLAN.md](PLAN.md) for
the design and the decision log.

## Running it

```sh
cargo run
```

The window opens where you left it last time, or on your home folder on a first run.

A debug build optimizes its **dependencies** but not clecta itself
([Cargo.toml](Cargo.toml)). That is not tidiness: decoding a track for its waveform took
16.7 s under a plain `cargo run` and 0.5 s with it, because the work happens inside
symphonia and unoptimized arithmetic is fifty times arithmetic. clecta's own code stays
unoptimized, so it is still debuggable and still rebuilds in seconds (PLAN §14a).

### As a macOS app

```sh
cargo build --release
./bundle-macos.sh
```

Gives `target/release/Clecta.app`, which Finder launches as an app rather than through
Terminal, and which keeps `clecta-data/` *beside* the bundle instead of inside it
(PLAN §11). The shipped binary is Intel, so on an Apple Silicon Mac bundle that instead:

```sh
cargo build --release --target x86_64-apple-darwin
./bundle-macos.sh target/x86_64-apple-darwin/release/clecta
```

## What works

- **Two players.** Play / pause / stop, a `M:SS / M:SS` readout, and **Load…** / **Unload**
  buttons each. Stop is a rewind, not a `Player::stop()`: the track stays loaded and plays
  again from the top (PLAN §7). Unload empties the player — asking first only when it is
  playing, since that is the one case where the button cuts sound (Q60).
- **A color per player.** Player 1 is blue and Player 2 pink: the number, the panel, the lane in
  the rhythm band, the cue, the fader and the button that loads into it. What the two share is
  violet (PLAN Q104, Q109).
- **A waveform per player.** The whole file is scanned once when it loads, on a thread of
  its own, and the strip fills in when it lands — around a third of a second for a
  three-minute track. The player is playable the whole time, and a band sweeps the strip
  while the scan runs so the wait is visible rather than mysterious. The part already
  played is coloured, and a playhead crosses it. **Click it to jump there, or hold and drag
  along it to scrub** — the transport does not change either way, so a playing track carries
  on from the new place and a paused one stays paused there. A scrub follows the pointer
  past either end of the strip and off the panel, and stops wherever you let go (PLAN §14a,
  §14b). Two buttons sit above it — **⇤ 0:00** and **⇥ music** — which send the playhead to
  the top of the file and to the top of the *music*, wherever the silence at the front ends;
  both edges of the music are drawn on the strip as green hairlines, so **⇥ music** lands
  somewhere you can see. A stopped player asked to move becomes **paused** at the new place,
  because "stopped" in this app means at the top of the track (PLAN §14c).
- **A rhythm band above the players.** Both players' music close up, one lane each, scrolling
  past one shared playhead: four seconds either side, at the player's *rate*, so two tracks
  matched with the rate sliders show the same beat spacing. Every beat is ticked and every bar
  lined, from the tempo and a downbeat the scan works out, so lining two tracks up is lining up
  their lines and their kicks. The bar is a guess from where the music accents, and can sit a
  beat or three off on a track with no accent on its one (PLAN §14f). It moves every frame the
  screen shows, smoothly, while staying on the audio's own playhead (Q96). Pressing a playing lane
  holds that player still, like a hand on a record, and letting go anywhere plays it on from
  there — on the other track's beat, to start it in phase (Q95). Dragging it while held moves
  the music under the playhead, and the release plays on from wherever it was left; a paused
  track's lane drags the same way, to cue it to a beat (Q97). A playing track's drag is heard
  as it is made, forwards and backwards, like a record under the cartridge: as loud as it is
  fast, silent when held still (Q98).
- **Three queues.** A cue under each player, and a shared **Next up** under the mixer.
  When a track ends, that player takes the next one — **its own cue first, the shared queue
  second** — and loads it *stopped* at 0:00, so nothing ever becomes audible without a Play
  press. A track ending is the only thing that pulls from a queue: adding files never starts a
  sound. **⤒ ⤓** on each queue add whatever the files pane has selected, to the top or the end;
  **✕ ▲ ▼** edit the selection; **← →** hand it to the neighbouring queue. Cue 1 and Cue 2 are
  not neighbours, so a track crosses through the shared queue rather than jumping.
  **Double-click a row to play it now**, out of turn — a cue goes to the player it sits under,
  the shared queue to whichever player is free — and the row leaves the queue, exactly as it
  would have when its turn came. Each footer shows how many tracks and **how long they run
  for**, with a `+` while something in the queue is still being measured or has no length the
  decoder can give. Queueing a track that is **already in one of the three queues** asks first,
  naming where it is — playing something twice is deliberate as often as it is a slip, so the
  app asks rather than deciding. All three queues survive a restart, and a queued file that has
  been deleted or renamed since is dropped rather than left to fail at the moment it is due
  (PLAN §7a).
- **Each queue decides what it does at the end of a track.** Two checkboxes on every queue:
  **Auto-load**, on to begin with, hands its top track to a player that has just run out;
  **Auto-play**, off to begin with, starts that track instead of leaving it stopped at 0:00.
  They are per queue, which is the point — Cue 1 can run the evening by itself while **Next up**
  stays a shelf you take from by hand. A queue with **Auto-load** off is skipped rather than
  blocking, so switching a cue off still lets the shared queue feed that player, and switching
  every queue off leaves the player stopped with full queues in front of it. **Auto-play** is
  drawn dead while **Auto-load** is off, since nothing is handed over for it to start. Both
  survive a restart, and a settings file written before they existed keeps the old behaviour
  (PLAN §7a).
- **…and when it does it.** A third control on every queue, under the two checkboxes.
  **Whole track**, the default, waits for the file to run out and starts the next one at 0:00.
  **Skip blanks** hands over when the *music* stops — skipping the run-out, the fade to nothing
  and the padding an encoder left — and starts the next track where **its** music starts. Per
  queue, like the switches, so Cue 1 can run an evening back to back while **Next up** plays
  what it is handed, whole. It needs to know where a track's music is, which is what the
  **Prepare folder** button below is for: a track nothing has scanned simply plays whole, and
  the last track of the evening always plays its run-out, since cutting it short would only
  stop the player early (PLAN §7b, §14c).
- **Select as many rows as you like.** Click to select, ⌘/Ctrl-click to add or remove one,
  Shift-click for everything in between, ⌘A for every row, Escape for none — in the files pane
  and in all three queues. The two keys act on the list you last pressed a row in, which wears
  a ring while it is the one they mean, and they leave every other list's selection alone: a set
  built in one queue is still there when you come back to it (PLAN §9a). Clicking a selected row narrows the selection
  to it on release, file-manager style — after a beat, because the click might still turn out
  to be a drag or a double click, both of which carry the whole selection (PLAN §9a). Everything that worked on one file works on the
  selection, **top to bottom**: **→ Player 1** plays the first and puts the rest at the top of
  that player's cue, **⤒ ⤓** queue all of them in order, a drag carries the lot, and
  **✕ ▲ ▼ ← →** act on every selected row. Queueing a batch where some tracks are already
  queued asks **once**, with three answers: queue them all again, queue only the ones that are
  not, or do nothing (PLAN §9a).
- **Drag anything anywhere.** Drag a file from the browser into a queue, drag a row up or down
  inside its queue, drag it across to another queue, or drag it straight onto a player to play
  it now — jumping the queue, and leaving the queue as it goes. A **green caret** shows the
  exact gap the row will land in, and the strip below the last row means "append", which is
  also the only place to aim at in an empty queue. Exactly one indicator is ever lit: a drag
  headed for a queue lights no player ring. To reach a row that is off screen, **rest the drag
  on a queue's header to scroll it up, or on its footer to scroll it down** (PLAN §7a, §10).
- **The mixer strip.** A volume fader per player and a crossfader, with a
  **Power / Linear** curve selector. The number beside each fader is the gain actually
  sent to that player, so the cubic taper and the crossfade are visible as they move.
  Every slider has its ends on buttons — **0** and **max** either side of each volume
  fader, **◄ 1 / centre / 2 ►** under the crossfader. The centre one earns its place: the
  ends can be reached by shoving the knob into the wall, but `0.5` exactly is a value a
  mouse lands on by luck (PLAN §8).
- **The files pane and the folder tree.** Each in its own pane with a draggable
  splitter. Click a folder name in the tree to show it, the arrow to open it. **Right-click a
  folder** and **Open folder** opens the folder itself in Explorer (Windows) or Finder
  (macOS) — the one thing neither of the two clicks on a row can do. Click a
  file row to select it, **double-click** a media row to load it into whichever player is
  idle, or use **→ Player 1 / → Player 2**. **◧ hide tree** in the status bar folds the
  tree away and brings it back at the width it had (PLAN §6, §9).
- **The folder keeps itself up to date.** Save a file into the folder you are looking at and
  the row appears; delete one and it goes. The OS does the telling — FSEvents on macOS,
  `ReadDirectoryChangesW` on Windows — so nothing polls and nothing runs while nothing
  changes, and a burst of twenty files arriving is one re-listing rather than twenty.
  **Refresh** and the keys **F5** / **⌘R** are still there, because a permission or a network
  mount can take the watching away and the manual door has to work when it does. Two keys
  because F5 is the refresh key on Windows and is swallowed by a Mac laptop's own function
  keys, while ⌘R is what a Mac reaches for (PLAN §9).
- **So does the tree.** Every folder shown open in the tree is watched the same way, on one
  watcher: make or delete a subfolder in Explorer or the Finder and the tree shows it without a
  click. A folder open inside a closed one draws nothing and is not watched (PLAN §9, Q88).
- **A folder of any size costs the same.** Only the rows on screen are built, so a
  20 000-file folder draws for what a 200-file one does. It was worth doing rather than
  assumed to be: 5 000 files cost **70 % of a core** at the playing tick before, and **9 %**
  after. Choosing a folder opens it at the top; a refresh leaves you where you were reading.
  The reading itself now happens on a thread of its own, like the waveform scan — 5 000
  files take 25 ms to list and 20 000 take 95 ms, and on the executor that is a frozen
  playhead rather than a late listing (PLAN §4, §9).
- **The players keep their height.** Drag the divider under them and that panel stays that
  tall whatever the window does — resizing the window moves the bottom of the *file list* and
  nothing else, since the players' rows are all fixed-size and would only gain empty space.
  Squash the window past the panel's own height and it compacts; pull it open again and it
  comes back to the height you chose, because the height you asked for is remembered
  separately from the height that fits. It holds *still* while you drag, which took three
  goes — PLAN §6 tells that story, and it is the best one in the file (PLAN §6).
- **Drag and drop, in and out.** Drag a row from the files pane onto either player and
  it loads *there* — the pointer is the app's the whole way, so the drag is truly aimed.
  Drag a file in from Finder / Explorer and it is aimed the same way: over a player, the
  **green ring** lights that player; over a queue, the caret shows the gap it will go in, and
  the queue scrolls at its edges. Let go over neither and it lands on **the idle player**,
  with the ring on it before you let go, so the rule is shown rather than sprung. winit gives
  no position with the drop, so the app asks the OS where the pointer is while the files
  hover (PLAN §10, Q91). Drop several files, or a
  folder, and it is a batch like any other: the first plays and the rest go to the top of that
  player's cue, every track under a folder included at any depth, in the order the pane would
  list them. Files that are not media are left out, and the status bar says how many
  (PLAN §10, Q90). **And out:** carry rows past the window's edge, from the files pane or a
  queue, and they become files for Explorer, the Finder or any app that takes a drop, always
  as a copy, so a queue keeps its tracks (PLAN Q92).
- **No audio device is survivable.** The app still browses, says so in the status bar,
  and offers **Reconnect audio** (PLAN §11). It also looks for a device by itself, once a
  second, while it has none. Unplug the interface mid-set and both players pause where they
  are; plug it back in and both tracks are back at those places, paused, within a second.
  Pulling headphones out while speakers remain is not a loss at all: the sound follows the
  system's default device and plays on (PLAN Q89).
- **It is portable.** Both faders, both rate sliders with their MT/KL switches, the crossfader,
  the curve, the folder, the window size,
  the players' height and the three queues come back next launch, from **`clecta-data/settings.json` beside the executable** —
  beside the `.app`, not inside it, on macOS. Nothing is written anywhere else: no
  registry keys, no `~/Library` unless the app itself sits somewhere unwritable. Delete
  the folder and you have deleted clecta. The file is written **two seconds after you
  change something**, and again when the window closes, so quitting any way at all — ⌘Q
  included — keeps your settings. Changing folder does not wait: it is saved the moment the
  listing appears, because navigating and quitting straight after is the ordinary way to use
  a browser, not a corner case. It is plain JSON you can edit: a value that makes no
  sense falls back to its default on its own, and a file that will not parse at all reads
  as defaults rather than stopping the app (PLAN §11).
- **A waveform is scanned once, not once per launch.** What has been worked out about a file
  — its shape and its length — is kept in **`clecta-data/cache.redb`**, beside the settings
  and travelling with them, so a portable install carries its own history. Reading a stored
  waveform takes **54 µs against the 73 ms** the scan it replaces took, and the array is
  bit-identical to the one a fresh scan would produce. An entry is good only for the file it
  was written for: change the file and it is scanned again, on the next launch. It is only a
  cache — **delete it whenever you like** and the app rebuilds it as it goes. Entries whose
  file has gone are dropped at startup, so it stays the size of the library it describes
  (PLAN §11a).
- **Prepare a whole folder in one click.** **Prepare folder** under the files pane walks the
  shown folder *and everything under it*, and works out the waveform, the length and the
  music's two edges for every media file it finds — four at a time, with a count of how many
  of how many are done and a **Stop** that takes effect on the next file rather than killing
  the four already decoding. Everything it finds goes in the cache, so the waveforms appear
  instantly afterwards and **Skip blanks** has something to work with. **Prepare selected**
  does the same for just the rows you picked. Beside them, **Clear cache** throws all of it
  away again, for every file, after asking — nothing is lost but the time to work it out again
  (PLAN §11b, §9a).
- **Every row says whether it is ready.** A column at the left of the files pane, before the
  `♪`: a **turning glyph** while a thread is decoding that file, and a green **✓** once the
  cache holds a full scan of it — waveform, music edges, tempo, key *and* rhythm, for that exact version of
  the file, which is the same test a load uses to decide it can skip the work. So a prepared folder
  is readable at a glance, still is after a relaunch, and stops being one the moment you edit a
  track. The spinner covers any decode, not just a batch one: load a track into a player and its
  row turns too. Clearing the cache empties the column (PLAN §11c).
- **How long the music actually runs.** The same scan that finds where a track's music starts
  and stops knows how long it lasts between the two, so once a file is prepared the files pane
  shows that in a column before the size, and a queue row shows it in front of the file's own
  length — `2:58 / 3:12`, the music first, because that is the number a set is planned against.
  It costs nothing extra: both are read from the edges the cache was already holding, so no file
  is opened for it. Blank until something has scanned the file (PLAN §14c).
- **How fast it beats.** The same decode counts the beats, so a prepared file also gets a tempo:
  `128.00`, two decimals, in a column before the playing time in the files pane and leading a
  queue row. Onsets from a loudness envelope, an autocorrelation for the beat and a few bins of a
  Fourier transform to sharpen it — no new dependency, because the obvious crate is C and the
  portable build bans a C toolchain. Reported raw between 65 and 200 BPM rather than folded into
  a narrower window: half-time and double-time are both genuinely true about a lot of music, so
  the app says what it measured and you overrule it. `--` for a file with no tempo in it at all,
  blank until it is scanned (PLAN §14d).
- **What key it is in.** The same decode again: a prepared file gets its musical key — `Am`,
  `F♯` — in a column just before the tempo in the files pane and the queues, because a set is
  matched by key before it is matched by speed. A Goertzel chroma over three octaves fed to the
  Krumhansl–Schmuckler profiles, no new dependency for the same reason the tempo has none.
  Sharps only, `--` for a file with no key to find, blank until scanned (PLAN §14e).
- **A rate slider per player.** 0% to 200% under the strip, with 100% the track's own speed and
  0% a pause — varispeed, like a record, so the pitch moves with it. The readout multiplies the
  track's corrected tempo by the slider and puts the key on the end (`150% · 192.0 · G`), a `100%`
  button jumps back to the value a mouse cannot land on by luck, and the slider is a fader rather
  than track state: it survives loads, unloads, track ends and a quit — it comes back where you
  left it, with its lock, since the lock is what the slider means. The re-timing and the playhead both live in a wrapper around
  every source: rodio's own speed stage cannot move a source that reports a single span, and the
  position it keeps is in the output's timeline rather than the file's, so the app reads the input
  itself and the strip stays truthful at any rate (PLAN §7c).
- **Sync.** Beside each `100%` button, it sets that player's rate so its tempo matches the
  other player's as heard. While both play, it also seeks at most half a beat so the beats
  land together, which the rhythm band then shows. It works once per press. It is greyed out
  until both tempos are known, and when the match would need a rate the slider does not have
  (PLAN §7c, Q93, Q94).
- **Nudges, `«` and `»`.** Held, the player runs 4% slower or faster; let go, it is back on
  the slider's rate, which never moves. For what Sync. leaves, drift, and tracks with no
  tempo found (PLAN §7c, Q94).
- **MT/KL — master tempo / key lock.** The checkbox beside the slider changes what it means:
  off, varispeed — the pitch moves with the speed, like a record; on, the tempo moves alone and
  the key stays put. A hand-written WSOLA time-stretch in the same wrapper, ~150 lines and no
  new dependency, sharing the varispeed's buffers and anchor so there is one mode switch and no
  two mechanisms to keep apart. The claim is pinned by a pair of tests on one tone: 150% is two
  seconds of output either way, reading 660 Hz off the lock and still 440 Hz under it. The
  readout says the same thing in words: the key on the end of it is transposed by the rate when
  the lock is off — a fifth up at 150% — and left alone when it is on (PLAN §7c).
- **Cue points.** Four numbered pads on each player. Press an empty one to keep the place, on the
  nearest beat if the track is playing; press it again to go back there; right-click to clear it.
  Set pads are amber, with a line each on the strip and in the rhythm band. They belong to the track, so they are there in
  either player and after a restart, and an unplugged drive does not lose them (PLAN §7d).
- **Loops.** `Loop 4` goes round four beats from the nearest one, with no gap, until it is pressed
  again; `/2` and `×2` make it anything from 1/32 of a beat to 32 beats, while it plays too, and `◄`
  and `►` move it by one beat. Let out of a loop shorter than a beat, a track is no longer in time
  with the other: that is what Sync. is for. The strip and the
  rhythm band show it as an amber tint. Clicking or jumping outside the loop ends it. It needs a tempo to count in, so it
  is dead on a track that has none (PLAN §7d).
- **Correcting a tempo by hand.** Right-click a row — in the files pane or in a queue — for a menu
  **at the pointer**, with **Correct tempo…**, **Reveal in Explorer** (or **Reveal in Finder**, on
  macOS), and a panel with `/2`, the number, and `×2`. The menu opens down and to the right of the
  click and flips to the other side near an edge, the way menus do; the position comes from one
  small custom widget wrapped round the window that only speaks when a right button goes down, so
  nothing is watching the mouse the rest of the time. Reveal is the menu's one exit to the outside:
  the file's folder opens in the OS file manager with the file already selected. That is the whole
  editor,
  because an octave is the only error a detector makes that you can see at a glance, and the two
  buttons are exactly reversible. Nothing is written until **Apply**; Cancel, Escape and a click
  outside are the same thing. A correction lives in `settings.json`, not the cache, because
  nothing can work it out again: **Clear cache** takes the detected numbers, **Clear tempo corrections**
  takes yours, and each asks first (PLAN §14d).

## What does not, yet

- **No video picture** — the audio track of an `.mp4` / `.mkv` / `.webm` plays, Opus included
  (PLAN Q71), and that is v1 (PLAN §14).
- **No loop on a track without a tempo** — its two ends cannot be put down by hand (PLAN §14).

## Checks

What CI runs (PLAN §12), all of which must be clean — and `./check.sh` runs the same list,
in the same order, on this machine (`git config core.hooksPath .githooks` makes every push
run it first):

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
sh scripts/probe-formats.sh
cargo clippy --all-targets --target x86_64-apple-darwin -- -D warnings
cargo deny check bans licenses sources
cargo audit
sh scripts/check-vendor.sh
```

All on the Rust `rust-toolchain.toml` pins, which rustup installs, with the macOS target, the
first time; CI installs the same one, so a newer stable cannot pass here and fail there. The
script needs `cargo install --locked cargo-deny cargo-audit` once per machine, and ffmpeg on
the PATH for the format probe, which it skips, and says so, without it.

The format probe makes, with ffmpeg, a stereo tone in each container and codec the app offers,
four more whose timestamps start late, a fragmented AAC one, and an MP4 and a WebM whose
picture ends before their sound, and fails unless each agrees with itself on its length, its
decode and where its seeks land, within 5 ms, and a seek made right after one to the end lands
as a fresh one does (PLAN Q72). Real files given as arguments are probed too, and so is each
line of `scripts/probe-files.local`, a gitignored list of your own; a file still being probed
after five minutes fails it. The last step compares each
vendored crate (rodio, symphonia's MP4 reader, MP3 decoder and Vorbis decoder, and `block`) with
its crates.io tarball: any difference outside the files it patches fails, and so does a change in
those files without a `clecta patch` marker (PLAN Q69, Q72, Q73, Q74).

Two more, run by hand. On Windows, `scripts/smoke-windows.ps1` launches an isolated copy of
the debug build, through `scripts/launch-windows.ps1`, which starts one for any look at the
real app, presses **Clear cache** and asks Windows whether the confirmation box is visible —
the one defect class no test here can reach (PLAN Q70). And for a real file on its own,
`CLECTA_PROBE="a.mp3;a.mp4" cargo test probe_files -- --ignored --nocapture` prints what the
app learns about each: both lengths, four seeks, and the scan.

CI runs clippy and the tests on **both** shipped targets — natively on Windows, and
cross-compiled against `x86_64-apple-darwin` on the macOS runner, which is Apple Silicon.
The supply-chain pair guards the dependency tree: the licence allow-list in
[deny.toml](deny.toml) is the minimal set the tree actually needs, and `cc` is banned so
that the day something wants a C compiler on a shipped target, CI says so rather than the
portable single-binary property quietly dying.

The release build is deliberately *not* a CI job — clippy already type-checks everything,
and `lto` costs minutes to re-prove something that only matters when shipping. Run it
yourself for that:

```sh
cargo build --release
```

`cargo test` covers the pure modules, plus the pure arithmetic inside the ones that are not
— anything needing a device or a real folder is manual (PLAN §12):

| Module | What is checked |
|---|---|
| `mixer.rs` | both curves at both ends and the centre, each curve's defining identity at the midpoint, the fader-at-zero invariant, clamping |
| `deck.rs` | every edge of the transport state machine, including a seek — which leaves a playing player playing and a paused one paused, but turns a *stopped* one into a paused one, since stopped in this app means at the top of the track; then the same edges driven with no audio device at all, which is what the app does when an interface is unplugged: Pause keeping the playhead where the listener last heard it while Stop rewinds, the file running out and the Stop button agreeing about where the player ends up, a seek on a stopped player moving the position and the label together, and an empty player refusing every one of them including the seek. Plus: Unload putting everything but the fader back to the empty state — the fader being the mixer's, and the scanning flag going with the track because nothing else would stop the animation; and the rate slider remembered with or without a device, surviving an unload like the fader it is, with its 0% end pausing the device rather than moving the transport; and a load clearing the outgoing track's shape and starting the sweep, the track's own scan filling the strip and the readout's tempo, and a scan for a track replaced since dropped without a word while the newer one keeps sweeping, while a failed scan of the loaded track stops the sweep and says so; and a loop ended by a seek outside it but not by one inside, refused past the end of the track with nothing changed, and a place outside it brought in on the same part of the beat, and moved by a beat either way but never before the start of the track, and every size from 32 beats to a thirty-second of one, named and as long as it says |
| `decks.rs` | what is only true of both players together, with no audio device: Sync.'s rate, which counts the other player's rate as well as its tempo and lands on the slider's 200% end exactly, with no rate at all for an unknown tempo on either side, a rate past 200%, a paused other player, a zero tempo and a `NaN`; its jump, made only while both play and never out of a loop; the Loop button starting on the nearest beat while playing and exactly where the playhead was left when not; an unaimed load never interrupting a playing player while an idle one exists; and a click on the strip that is no place in the track moving nothing. Then three with a real file on the real engine, drained by the test: a track that ran out named once, stopped at the top and able to play again, one cut early where the queue says and never out of a loop, a scratched record staying where the hand left it, and a new device told the place, the rate and the lock of what was playing on the old one |
| `drag.rs` | the bookkeeping of a drag: a press on nothing carriable arming nothing, exactly one indicator — the caret in the hovered queue or the ring of the hovered player, never both — a leave reported after the next enter not wiping it, files from outside ringing the idle player over nothing and lighting the player or the gap they are over (PLAN Q91), the files of one OS drop landing together and the next drop being its own, a hover heard only while something is aimed and taken away when the files leave the window, a drag leaving the window handing over what it carried and clearing everything behind it (Q92), a release over nothing being a plain click that still disarms, and a release on a queue edge stopping the scroll, a disarm stopping it too; and a drag whose queue was renumbered under it — a track handed over mid-drag — no longer counting as what was carried, so its release moves nothing (Q80) |
| `select.rs` | what a press means — plain replaces, ⌘ toggles, Shift takes the range, and Shift wins when both are held — a range that is inclusive at both ends whichever way it was dragged, and only a plain press on a selected row deferring to its release; then the two-stage collapse that deferral feeds — press, release and timer firing the click exactly once, a press anywhere abandoning the pending stage and only that stage whichever side of the row's own message it lands on, a claimed click owing nothing at either stage, and a new press abandoning an older click's deferral by itself |
| `browser.rs` | extension → kind, the natural-numeric sort, the hidden filter, a selection surviving (or not) a refresh — and the selection itself: each of the three click kinds, a shift-click adjusted by a second one, a range with no anchor falling back to a plain click, the selection coming back in **row order** however it was clicked, ⌘A meaning every row *on screen*, and a `.txt` that can be selected but is never handed to a player; then the ready marks — a refresh keeping the mark of a row it still lists and dropping the one it lost, a file worked out while the pane shows it getting one, a path the pane has never heard of not, and clearing the store clearing the column — and the playing time and tempo riding in the same map, a scanned file's seconds and beats coming back together, a scanned *silent* one coming back marked with neither, and a file nobody has scanned told apart from both |
| `tree.rs` | expand asks for a re-list, reveal asks only for what was never listed, collapse keeps its cache, `None` ≠ `Some(vec![])`, and the folders it watches are exactly the open ones it shows — an open folder under a closed one is not among them |
| `paths.rs` | `clecta-data/` beside an ordinary binary, beside the `.app` for a bundled one, and no walk-up for a folder that merely looks like a bundle |
| `plan.rs` | the one part of PLAN.md the build can check: every pin in `Cargo.toml` is what `Cargo.lock` resolves, and PLAN §3's table names the same version in that dependency's row — the table had gone stale once, and the first run of this test found a pin the last upgrade had missed |
| `cache.rs` | the record encoding without a database — an exact round trip, a changed size or timestamp reading as a miss, another format byte read as a miss rather than as noise, a length told apart from the absence of one, a tempo told apart from the absence of one with a stored `NaN` or negative read as a miss, a key told apart from the absence of one with a byte past the twenty-four keys read as a miss, and a payload that is not a whole number of columns thrown away rather than truncated — then one pass over a real database in a temporary folder: store a whole scan and get the same one back, rewrite the fixture and watch its entry go stale, delete another and watch pruning drop exactly its three entries — one per table, which is what says the whole scan was written and not just its first third — then clear the lot and confirm the store still works; and what the files pane asks: "prepared" naming the file that has every table and not the one still missing a trim — a state the interface can no longer produce, so the test writes it through the private door, which is what an older build effectively is — and a listing's own size and modified time building the same stamp a `stat` does, with the playing time and the tempo read back out of the same answer — the seconds between a scanned file's edges and the beats it runs at, a mark with neither for one scanned and found silent, and nothing at all for the one still missing a table; a rhythm with a grid and one without surviving a round trip, and a torn downbeat reading as a miss |
| `app.rs` | what a divider drag may store: a drag inside the bounds kept to the pixel, a drag past the bottom still leaving the browser its minimum at every window height, a drag above the top reading as the floor, and an impossible window storing a finite height; plus what each key means — F5, ⌘R, ⌘A and Escape yes, a bare `r` or `a` no — and the row menu opening the tempo editor: a queue row of a file from another folder still saying what the detector found, a corrected row showing its correction while the editor says what was detected, and a row with no tempo opening no editor; then the app itself, built with no window: every field of the settings file put back and gathered again, restoring not counting as a change while each kind of setting moved does, and a value set to what it was does not; and a handover skipping a file that will not load, playing the next and saying so, and with nothing loadable left keeping the stopped track without starting it again |
| `prepare.rs` | the folder scan's bookkeeping, through the calls the app makes: a whole ten-file scan run an answer at a time — the fan-out never exceeded, every file out exactly once and in order, none left unaccounted for — the first hand-out filling the fan-out and no fifth going out until one comes back, a **Stop** that hands out nothing more while still waiting for the four already decoding, those four reporting **out of order** so that exactly one row stops spinning per answer, and a stray or repeated answer counting for nothing |
| `measure.rs` | the cache's contract with the files, against a real store in a temporary folder: a scan stored and a second one read back from the store rather than decoded again, a scan that fails storing nothing, "no length" remembered as an answer, and a queue measurement reading a scan's numbers only once something has scanned the file, and never claiming to have prepared it |
| `waveform.rs` | a scan staying bounded for a file of any length, a halving keeping the loudest sample, a `NaN` not blanking its column, and every pixel column of every width in range; then the music's edges — a leader and a run-out found to the sample, a file of silence having no edges rather than edges at its ends, one loud sample being enough to be one, and a channel not being a second (a stereo file holds twice the sample rate per second, and getting that backwards puts every trim at twice its real depth), and how long the music runs between them — four seconds of leader and two of run-out subtracted away, and edges the wrong way round giving `0:00` rather than the panic a `Duration` subtraction would otherwise be; then the tempo — a click track built at 100, 128 and 174 BPM read back to a fiftieth of a BPM (174 on purpose, since 87 fits every other click just as well and the faster reading has to win), a channel not being a beat either, and the two kinds of nothing: silence, a clip too short to hold two of the slowest beats it is asked about, a rate the decoder would not answer for, and a stream of `NaN`s all having *no* tempo rather than a number somebody would act on; a beat that falls between two bins found all the same, at 130 and at 100 BPM (PLAN Q110), and a dotted rhythm counted in beats rather than at its own spacing (PLAN Q99); then the key — a tonic-weighted C major scale reading back as C and an A harmonic minor reading back as A minor (the minor third against the same spelling's relative major is the discrimination that matters), silence, a clip shorter than one analysis frame and a rate of zero all having *no* key, and the label printing sharps with an `m` for the minors; and the rhythm (PLAN §14f) — a downbeat landing on a click track's beat however late its first click starts, and on the kick rather than between it and an off-beat hat, or on a soft sound out of a silence, and where that kick starts rather than where it is loudest (PLAN Q111), the accented beat of four starting the bar, the envelope one loudness every 10 ms scaled to the loudest with a bin longer than a step filling every step it covers, and a file with no tempo keeping its envelope and having no downbeat |
| `queues.rs` | what is true of the three queues together: the arrows reaching a neighbour and only a neighbour, the next track coming from a player's own cue before the shared queue and from the shared queue when the cue is empty, a queue with **Auto-load** off being skipped rather than ending the handover (a cue switched off still lets the shared queue feed that player) while both switched off stops the player with full queues in front of it, a duplicate found in whichever queue actually holds it rather than only the one being added to, a row on its way out of a queue not counting as its own duplicate while a second copy elsewhere still does, which tracks get sent off to be measured (one entry per file rather than per row, and asking twice in a row giving the batch and then nothing, because recording what went out is part of asking), one answer settling every row holding that track, and three panels keeping three scroll offsets; plus the three edits the duplicate warning stands in front of — the warning's answer filtering a batch by position (Yes keeping repeats, No only the fresh ones, Cancel nothing, rows zipped with tracks filtering together), a batch with no repeats queued without a word, **Cancel** leaving every queue as it was whichever way in, **No** on `→` moving exactly the rows it admits while the repeats stay behind whole, a drag across queues taking out only what lands, and a reorder never asking while a copy from the files pane takes nothing out; the layout a held edit is checked against changing when a handover renumbers a queue and not when a length lands (Q83); and the handover as one decision — the last track of the evening playing its run-out while a next track cuts it, a track nobody scanned playing whole, the *supplying* queue's setting deciding when rather than the player's cue, its top track taken and started as its own queue says (at the top and stopped, or at the music and playing), and nothing to hand over taking nothing |
| `grid.rs` | every fourth beat from the downbeat a bar in both directions with nothing placed before the file starts; a place going to its nearest beat; Sync.'s seek landing in phase with another tempo and another downbeat, within half a beat, a beat later rather than before the file's start, and nowhere at all when already in phase; and a tempo that is none marking nothing, moving nothing and giving a loop no beat to count |
| `known.rs` | one answer landing in every place that shows it — the trim the players read, the mark on the pane's row, the queued rows holding the file — and a job that could not say taking nothing away: a queue measurement that found nothing neither un-learns a trim nor takes a mark off a row; and a player's own scan, through `Facts::scanned`, settling a queued row measured before the load exactly as it marks the pane, while a scan that failed prepares nothing and still settles the length |
| `focus.rs` | which list the two keys mean: the files pane until a queue row is pressed, ⌘A filling the focused list and leaving the other three empty, and Escape emptying the focused one while three stay selected — a set built in one list surviving a look at another |
| `fsio.rs` | the recursive walk: media at every depth and nothing that is not media, in the pane's own order, with an unreadable root an error and an unreadable folder deeper down skipped in silence; and what a drop from outside holds to play — its files and everything under its folders, sorted whole so an album dragged by a middle track still starts at its first, a track dropped with its own folder once, non-media counted rather than played |
| `ui/waveform.rs` | the strip's geometry — the scanning band sliding in and out rather than appearing, and never drawn outside the strip at any phase, a bar stopping a pixel short of the strip's edges however far past full scale its column went (PLAN Q73), and a click mapping to the fraction under it and never to one that would panic a `Duration`; plus the scrub's three rules — a press arms only over the strip, a move seeks only while the button is held and follows it outside the strip too, a release disarms wherever it happens — and the one they could not see: the four events macOS really sends for a single click, replayed in order, adding up to exactly one seek |
| `ui/rhythm.rs` | the band's geometry (PLAN §14f) — a column drawing the loudest 10 ms step it covers and still drawing a step narrower than itself, silence before and past the file and for a scan not yet landed; a loop's tint or a cue point's line cut at the lane's ends and gone past them; and a press grabbing the lane it lands on, split at the middle of the gap, and only a loaded one; a dragged lane following the hand at its drawn scale, later music to the left, more file at 150%, never before the start, and still moving at the slider's pause end; and the drawn playhead, against an audio thread publishing in 34.5 ms steps at 150% and 60 frames a second, moving every frame within 2 ms of file of the rate and never further than one step from the true playhead, while a seek and a late frame jump, and never drawn outside a loop of any size by more than such a step |
| `queue.rs` | when a track gives way early — the music stopped *and* this queue asked to skip the blanks *and* somebody has scanned the track, so a queue set to **Whole track** never cuts and an unscanned one plays whole rather than being cut at zero — and where the handed-over track starts, the same setting answering again: the music's first edge for a queue that skips the blanks, the top for one that plays whole or a track never scanned — plus what every queue edit does to the selection — an insert above it carries it down, a remove above it pulls it up, removing the selected row lands on what slid into its place, a shift takes the highlight with the track — plus a drag within a queue landing where the caret was (both directions, past the last row, the two carets that touch the row itself, and every from × to keeping the contents unchanged) — and the same again for a whole block of rows, which keeps its own order, lands as a block, and comes out highlighted, checked over every pair of rows to every caret — plus the multi-row gestures: each of the three click kinds, a block and a scattered pair each shifting together, a selection touching the end it moves towards blocking the *whole* move, and taking only some of a selection leaving the rest highlighted; the running time (a measured row with no length keeps the total's `+` for ever); and a scan landing on a row that was measured long ago, since that is the order it happens in, without a later queue edit taking it away again — one fact now rather than two, since a row with a playing time and no tempo beside it was never a state anything could produce; and an index only holding the track that is still under it, so a delayed click on a queue that shifted meanwhile drops rather than firing on the row below; and ⌘A on a queue leaving the anchor on the top row, so a Shift-click straight afterwards shortens the set from the top rather than from wherever the last click was, with clearing taking the anchor with it and an empty queue selecting nothing at all |
| `ui/queue.rs` | the footer's count and running time, and an empty queue saying nothing at all rather than `0 · 0:00`; and which way the two arrows may move a selection — the top row, the last row, the middle, a block touching either end, the whole queue at once, and the single row of a single-row queue |
| `ui/browser.rs` | which mark a row wears — nothing, the spinner, the `✓` — and that a file being *re-*scanned spins rather than keeping the `✓` it already earned; plus a load button counting its rows only once there is more than one |
| `ui/deck.rs` | the strip's three arithmetics: the music's edges as fractions of the file, a stale trim past the end clamped to the strip rather than drawn off it, a stream with no length and a zero-length track both drawing no marks at all, and a playhead a tick past its own total — which the app produces twenty times a second at the end of every track — reading as exactly the end; plus the rate readout multiplying only a tempo it actually has and naming only a key it actually has; and the transposition behind that key — a fifth up at 150% off the lock, minor-ness travelling with the root, exactly nothing under the lock, which is MT/KL's whole claim, an octave down landing on the same key rather than a negative root, and the 0% end showing the track's own key rather than the pitch of silence |
| `audio/stretch.rs` | the wrapper changing nothing and counting everything — pass-through sample for sample, with the count landing in the file's own seconds — a seek moving the count to where the decoder landed rather than what was consumed, and the rate surviving a load the way a fader does while the playhead resets; then the rate slider itself, twice over on the same 440 Hz tone: three seconds at 150% come out as two seconds either way, reading 660 Hz off the lock — the pitch going up with the tempo, like a record — and still 440 Hz under it, which is the key lock's whole claim. Both with the playhead running the input's three seconds rather than the output's two. Then a record under the hand: held still it falls silent within milliseconds and stays put, pushed forward and pulled back past where it was taken it gets there sounding, and let go with no seek it plays on from where the hand took hold, faded back in; a seek under the hand leaves it still and silent at the new place, the old move not replayed; and a groove decoded for a track since replaced refused; and a loop going round to the sample and playing on out of it, one whose audio comes late joined in time, and the playhead inside it at any rate, key lock or not, and one moved ahead played into without the playhead leaping, one moved back rejoined in time, and one shorter than a block or than its own seam kept to without a click; and a piece of decoded audio landing at the very moment it is given up dropped, however often that is tried |
| `ui/tempo.rs` | that a panel opening leaves the window at the same place in iced's widget tree, the kind of widget there unchanged, so no list loses its scroll offset to a right-click; and where a panel opens: down and to the right of the pointer, flipped to the other side of it near either edge rather than slid along the window's own (a menu slid to the edge covers the row that was clicked), a pointer that exactly fits staying put, and a window too small for the panel putting it in the corner rather than off the top-left; plus the quiet line under the editor: what the detector said, shown only while it differs from what the panel shows — compared as the two decimals on screen, so halving and doubling back says nothing rather than "detected 128.00" under a 128.00 |
| `audio.rs` | the things here that need no audio device — the engine itself on a mixer the test drains as the device would, a player playing a 44.1 kHz file at its own rate after a 48 kHz one (PLAN Q84), and a seek back in a playing WebM without cues re-opening it and landing where it was aimed rather than staying put while saying it had moved (PLAN Q86); one scan of a real file (a generated WAV, silent for a second then loud for a second, whose music is asserted to start at exactly one second and run to two), and one measurement of another, plus a missing file answering "no length" rather than failing; a decode keeping what is past full scale up to a cap of 1.5, with a `NaN` turned to silence, and the two players' sum coming out of its limiter untouched when quiet and under full scale when loud (PLAN Q73); then a generated MP4 laid out like every downloaded video, picture first and sound second, each on its own clock: it measures as long as its sound, decodes to exactly its sound's samples with none of the picture's bytes among them, and a seek half a second in lands on the frame it was aimed at — the three things the vendored rodio fix (PLAN Q69) changed; and the same for a WebM as video sites serve it, VP9 first and fifty real Opus packets second: one second long, exactly its 48 kHz frames decoded (the encoder's pre-skip played, so a seek and the start share one timeline), and a seek half-way leaving exactly half — the decoder symphonia lacked (PLAN Q71); then two files whose last packet is padded, a WebM whose header ends 10 ms before its packets do and an Ogg Opus whose last page trims 10 ms, each ending where it says, a WebM without cues, which symphonia can only seek forward in, landing a seek on the next packet rather than further on, and one near its end still seeking, a WebM whose first cue comes after its first sound still seeking before that cue, a WebM whose timestamps start 2 s late timed from its first sound, an MP4 whose edit list skips the start of its sound playing only what the edit says, as an AAC file's priming now is, also when its clock ticks twice a frame, when its clock does not divide the rate, when the edit starts and ends partway through a stereo packet, and when it runs a tick past the sound, while one far past it plays the media whole, an MP4 whose picture track has an edit still seeking near its end, and one whose picture ends before its sound seeking past the picture's end, the MP4 reader's next packet then the sound's, and a fragmented MP4 seeking to a fragment's first sample (PLAN Q72). `assert_one_timeline` holds most of these to the same three answers: the header's length, the decoded sound, and what a seek to the middle leaves; and a groove for a scratch starting exactly where it says, sample for sample, eight seconds either side of the hand; and a loop on the real engine holding the player between its two ends until it is let go, and one far behind the decoder given audio all the way up to it |
| `settings.rs` | a round trip, every broken file reading as defaults, a missing field keeping its default (including the newest: a file written before tempos could be corrected has corrected none, and one written before the rate slider plays at the track's own speed rather than the `0.0` a bare default would give, which would open both players silent), an out-of-range value falling back alone — including a rate outside the slider's own travel and a `NaN` one, while its two ends, 0% and 200%, are values the slider really has — a folder or a queued track that no longer exists being forgotten, and a corrected tempo surviving only if it could be drawn — a deleted file, a non-media file, a `0`, a negative and a `NaN` all dropped, the good one beside them kept; and the three queues zipping out of the file's two orderings — paths per player, switches per drawn queue — and back in, each keeping its own paths and its own switches; the mixer coming back as it was left; and cue points kept, empty pads included |
| `ui/mod.rs` | which rows a pane builds: a short list built whole, the window moving by whole rows as it scrolls, the end of a long list still filling the pane, a negative or `NaN` offset still naming real rows, and the same offset naming a different row at the queues' 22-pixel pitch than at the files pane's 24 — plus the spinner showing all four of its frames in order over one turn, and no phase indexing past the last of them — plus eliding, sizes, the calendar (including a leap day), the clock, and the six states of a row's times — blank, `--:--`, a plain length, `2:58 / 3:15`, and the one order that would print a separator with nothing after it — plus a tempo's three: blank, `--`, and always two decimals, including a round 128, a 127.999 that rounds up to it, and a hundredth landing on the boundary; plus a key's same three: blank, `--`, and the tonic's name; and how a hand correction reaches a row: it replaces whatever the detector said, including the `--` of a file found to beat at nothing, it keeps only its octave when the detector has since measured better (PLAN Q99), it shows even on a file nothing has scanned, and a file nobody corrected comes back exactly as it went in; and each player's color readable on the waveform's bed and under a button's label, and the only thing its theme changes |

Twenty-five things the suite cannot reach, all of which need a window a person can look at — or,
twice, listen to. **Five of the twenty-five pass on macOS, by hand**; the last twenty are new and
unchecked. The last rounds are why the list exists: four of the app's defects so far were
found here and none of them by a passing test. The fourth is the sharpest — an item already
marked *confirmed* was confirmed by eye, and the defect was audible only.

- **The close-button save.** ⌘Q *was* the open question here, and the answer was that it
  never reaches the app at all — so the settings are now written on a two-second throttle
  as well, which is what a kill, a crash or a ⌘Q relies on (PLAN §11). Both halves of the
  portability check are confirmed on macOS without a click: a bare binary and a bundled
  `Clecta.app` each create `clecta-data/` beside themselves with nothing in `~/Library`,
  and a run started with an oversized window writes the resized value while still running.
  The close *button* is confirmed with one.
- **The drop gestures themselves.** The policy and the targeting are pure and tested; the
  pointer bookkeeping around them — the ring lighting on one player, the drag disarming
  when it is let go over nothing, a release over a button not leaving it armed — is
  wiring that only a real drag exercises (PLAN §10).
- **What the waveform looks like.** Its numbers are checked three ways — unit tests, a real
  decode, and a printout from the running app — and the first version was still invisible,
  because the bars were painted thirteen levels of grey away from the panel behind them.
  Numbers cannot catch that; screen capture from a script is blocked by the same permission
  wall as scripted clicking, so it takes an eye (PLAN §14a).
- **The seek gesture.** The playhead lands where the pointer was, a playing track carries on
  and a paused one stays put, and the cursor turns into a hand over a loaded strip and not
  over an empty one. Confirmed, first try — and still wrong, which is why this list exists.
  Everything *visible* about it was right; what a look could not catch was that a click
  seeked twice, replaying a tenth of a second of audio from the click target. It took an ear
  on a playing track, and the cause was an event nobody knew the platform sent (PLAN §14b).
  **Worth one more listen** now that a click publishes one seek.
- **The scrub.** *Not checked yet.* Its rules are a tested pure function, so what is left is
  everything the rules assume: that a drag off the strip keeps sending moves, that the
  release still arrives when the button comes up outside the window, and that a seek per
  pointer move does not make a playing track stutter — the one `ponytail:` note this feature
  left behind (PLAN §14b).
- **A long folder, scrolled.** *Not checked yet.* The arithmetic is tested and the CPU is
  measured, but neither can see the pane: that the scrollbar is the length the folder
  deserves, that rows do not jump or blank out while the wheel turns, that the row under the
  pointer is the row that gets selected, and that choosing a folder opens it at the top while
  a refresh does not move. `/tmp/clecta-bench-5000`-style folders are made with a one-line
  Python loop (PLAN §9). Now also: that nothing hides under the scrollbar. iced paints the bar
  over the rows unless a gap is reserved, which a queue's running time found first, and the
  same gap is now reserved in all three queues — so the check is that a long name, a date and a
  running time all end before the bar begins, and that anything too short to scroll still uses
  its full width.
- **Dragging the divider, and then the window edge.** This is the one that failed, twice.
  The height had been measured with a probe widget and was exact every time, and the panel
  still *wobbled* as the window's bottom edge moved: iced lays out at the new window size a
  frame before the app hears about the resize, so any height worked out from the window is
  one frame stale. The first fix removed most of those and left one — the ceiling that
  decides when to compact — which binds precisely when the edge is being dragged, so the
  wobble survived it. The height is now a literal that never consults the window at all, and
  iced does the compacting (PLAN §6).
- **Cue points and loops, by ear and by hand.** Seen in the running app on a real WebM, driven by
  a script: pads and lines lighting, the playhead staying in the loop, a resize, a jump out of it
  and a cleared pad. *Not checked yet:* what a loop's seam sounds like, with the key lock on and off,
  and the pads and buttons under a real mouse, the right-click above all (PLAN §7d).
- **The refresh key.** *Not checked yet.* Which key is refresh is a tested branch; whether
  the OS hands that key to the app is not, and it is exactly the doubt that made this two
  keys — F5 on a Mac laptop is the keyboard-brightness key unless the function-key
  preference is flipped, so ⌘R may be the only one of the pair that works here, and F5 the
  only one that matters on Windows (PLAN §9).
- **The watcher across a folder change.** Watching itself *is* confirmed from a script — a
  file added, three added at once, one deleted, then an idle folder, all read back from the
  running app — and by hand on `notify` 9.0.0-rc.8 (2026-11-14): a file added appeared and one
  moved out went, at once. What a script cannot do is click a folder in the tree, and that is the case
  worth an eye: the watcher is keyed on the path, so choosing another folder has to tear the
  old one down and start one on the new place, with no watcher left behind (PLAN §9).
- **Aiming a drop from outside, on macOS.** *Not checked yet.* `os_cursor`'s AppKit half
  compiles and lints for `x86_64-apple-darwin` and has never run. Drag a file from the Finder
  over Player 1, Player 2, a queue row and the files pane in turn: the ring, the caret and
  the idle player's ring should follow the pointer, with the rows lit where the pointer is
  and not offset vertically, and a Retina screen should not halve or double where they light
  (PLAN Q91).
- **Dragging out, on either system.** *Not checked yet.* Carry a files-pane row, then a queue
  row, out of the window onto the desktop or a folder: a copy of the file should appear there
  and the queue should keep its row. Hold the drag a moment past the edge first: on Windows the
  window stops redrawing until the drop (PLAN Q92). Bring one back into a queue: it lands as a
  drop from outside, a copy.
- **The four queue drags, and the scroll edges.** *Not checked yet.* The arithmetic of a
  reorder is tested exhaustively, and so are the bookkeeping's rules since `drag.rs` (Q75) —
  but not the events the panels send it, and that is the half that has always broken here:
  that the caret lights in the gap the row will actually
  land in, that moving between two rows never leaves both or neither lit, that leaving a queue
  clears its caret without clearing the ring of the player the pointer has moved onto, and
  that a drag released over nothing leaves everything exactly as it was. The autoscroll adds
  three of its own: that resting on a header or footer scrolls at a speed you can stop on the
  row you meant, that the rows keep up with a scroll no pointer asked for, and — the one that
  cannot be tested by trying it once and it working — that **letting go while resting on an
  edge stops the scrolling**, since the widget that would report the pointer leaving is
  destroyed by the same release (PLAN §7a, §10).
- **A queue handing over at the end of a track.** *Not checked yet*, and the one worth
  waiting for: what the handover decides is tested (Q78), but not the handover itself — that a track
  running out really does load the next one, that it lands *stopped* rather than playing, that
  the title and the waveform follow it, and that the shared queue is reached only when that
  player's own cue is empty. It needs two short tracks and a minute of listening (PLAN §7a).
  And with a renamed-to-`.mp3` text file queued between them: the handover skips it, the next
  track loads at once, and the notice names what was skipped (Q82).

  The two switches are checked in the same minute, and they are the half a pure test cannot
  reach: that **Auto-load** off really leaves the player stopped with a full queue under it,
  that a cue switched off still lets **Next up** feed that player, that **Auto-play** starts
  the handed-over track and *only* the handed-over one — a double-clicked row still lands
  stopped — and that **Auto-play** greys out the moment **Auto-load** is unticked (PLAN §7a).

  And the end of the *last* track, which is the same minute again: a track that runs out with
  nothing queued behind it must still be playable, because rodio consumes the source it
  finishes and the app has to put the file back before **Play** means anything (PLAN §7).
- **Selecting several rows.** *Not checked yet*, and the gestures are the half a pure test
  cannot reach: that ⌘-click adds without the pane scrolling or the row jumping, that a
  Shift-click over a *virtualized* list selects the rows between and not the rows built — the
  pane only builds what is on screen (PLAN §9), so a range across a thousand rows is the case
  worth trying — that ⌘A and Escape reach the app at all, and that the modifiers are the ones
  the app thinks they are after clicking away to another window and back, which is the
  `ponytail:` note this leaves behind (PLAN §9a). Now also: that the focus ring moves to the
  list whose row was pressed and that the two keys follow it, which the pure test can say about
  the rule but not about the press that sets it.
- **The batch actions.** *Not checked yet.* That **→ Player 1** with five selected really does
  play the first and leave four at the top of Cue 1 in order; that a drag of five carries all
  five and drops them where the caret is; that **▲** with a block moves the block; and the
  duplicate dialog's three answers, which is the one to try deliberately — Yes queueing all,
  No queueing only the fresh ones, Cancel leaving every queue exactly as it was, with the
  buttons reading sensibly on the platform's own dialog (PLAN §9a). And one that only the app
  can show, since the order of load and take lives in `update`: a batch whose first file the
  player refuses — drag a renamed-to-`.mp3` text file out of a queue onto a player — leaves
  every queue exactly as it was, with the reason in the notice (Q81).
- **A handover that skips the blanks.** *Not checked yet*, and it is the one this whole
  feature is judged by, because everything about it is a matter of taste rather than of
  arithmetic: that the cut lands where the music actually stopped rather than a beat early,
  that the next track comes in at its own first note, and that the two together sound like one
  set rather than two files. It needs a track with a real run-out — a fade, or the four seconds
  of nothing an album's last track ends with — and the folder prepared first, since a track
  nothing has scanned deliberately plays whole. Then the case with nothing behind it: the last
  track of a queue must play its run-out rather than stopping early (PLAN §7b).
- **The two buttons above the strip.** *Not checked yet.* That **⇥ music** lands on the green
  hairline and not near it, that **⇤ 0:00** goes back to the very top, that a playing track
  keeps playing from the new place and a paused one stays paused there — and the new rule,
  that a *stopped* player becomes **paused** rather than staying labelled stopped somewhere it
  is not (PLAN §14c).
- **Preparing a folder.** *Not checked yet.* The counters are tested and the walk is tested;
  what is not is the minute it runs for — that the count climbs steadily rather than in jumps
  of four, that the app stays usable and a track keeps playing without stuttering while four
  threads decode, that **Stop** stops it within a file or so, and that pressing it and starting
  again immediately does not double-count. Then the point of it: load a track from that folder
  and watch the waveform appear with no sweep at all (PLAN §11b).
- **The rhythm band.** *Half checked, on Windows, by screenshot* (PLAN §14f). With the same song
  loaded into both players and moved partway in, both lanes fill, the beat ticks sit at the start
  of each hit, the bar lines read through a loud passage, and two players left a fraction apart
  show their lines visibly offset. Still unchecked, because a screenshot is silent: that the
  lanes scroll smoothly while playing, every frame rather than in the tick's steps, with a
  seek still a clean jump (Q96), that a rate slider moved off 100 % visibly tightens or
  widens its lane's spacing, and that matching two different songs by ear brings their lines
  together on screen.
- **Sync. and the nudges.** *Not checked yet* (Q94). With two songs of different tempi both
  playing, Sync. on one should bring its beat ticks onto the other's in the band at once, and
  stay there; how far they still sit apart is the seek's latency, which nothing has measured.
  Holding `»` should then slide that lane's ticks visibly ahead, and letting go, even off the
  button, stop them, with the readout never moving. And the rate row should still fit, with
  the slider usable, at the launch script's 1180-pixel width.
- **Holding a lane.** *Checked by the user on Windows* (Q95): a press on a playing lane
  silences that player and freezes its lane, and the release, on the band or off it, starts it
  again from the same place.
- **Dragging a lane.** *Not checked yet* (Q97). A grabbed lane should follow the hand pixel for
  pixel, with a closed-hand cursor, and the release should play on from exactly what is under
  the playhead, with no blip of the old place first. A paused lane should drag the same way and
  stay paused at its new place; an empty lane should show no hand and take no press.
- **Scratching.** *Not checked yet* (Q98). On a playing track, a drag should be heard as it is
  made — higher and louder faster, backwards when dragged right — with no click when the lane
  is grabbed or let go, and silence while it is held still. The first fraction of a second
  after the grab is silent while the groove decodes; how long that is on a real file is
  unmeasured. A paused track's drag should stay silent.
- **Clearing the cache.** *Half checked, on Windows, by script.* The dialog appears, in front,
  and **OK** clears: the status line says `cache cleared`. On Windows it first did neither —
  the box was created hidden and the app hung (PLAN Q70). Still unchecked: that **Cancel**
  really does nothing, that the waveform of a *playing* track is not blanked by it, and that
  the next track loaded after it sweeps again — which is the whole visible difference between
  a cache that was cleared and a button that lied (PLAN §11a, §11b).
- **Dialogs that keep the window moving.** *Partly checked, on Windows, by hand* (PLAN Q83). With
  a track playing, **Load…** on either player leaves the playing alone, the playhead and the
  time keep moving behind the file dialog, and the window takes no clicks while it is open.
  Still unchecked: the two answers that arrive about a world that moved on — an Unload question
  left open until its track ends and hands over unloads nothing and says so, and a duplicate
  warning from **← →** left open across a handover out of that queue moves nothing — and, on
  macOS, that every dialog is a sheet on the window and the `CFUserNotificationDisplayAlert`
  log line is gone.
- **Playing a queued row on demand.** *Not checked yet.* That a double click on a cue row
  loads it into the player it sits under and on a **Next up** row into whichever player is
  free; that the row leaves the queue either way; and that the press which opened the double
  click has not left a drag armed behind it — the release lands after the row is gone
  (PLAN §7a).
- **The duplicate warning.** *Not checked yet*, and it is the search and what each answer does
  to the queues that are tested (Q76), rather than the dialog: that the box actually appears on
  all four ways in — **⤒ ⤓**, a drop from the files pane, a drop from another queue, **← →** —
  that a drag onto a player never asks, and the one
  worth watching for, that a modal opened on a mouse *release* mid-drop leaves nothing armed
  behind it (PLAN §7a).
- **The ready column.** *Not checked yet*, and half of it is a font question a test cannot ask:
  that `◐ ◓ ◑ ◒` and `✓` actually render on both targets rather than as a missing-glyph box.
  Then the behaviour — that exactly the four files being decoded turn and they turn together
  with the players' strips, that ticks appear behind the scan as it goes, that they are still
  there after a relaunch, that touching a file on disk takes its tick away on the next refresh,
  and that **Clear cache** empties the column while the playing track's waveform stays
  (PLAN §11c).
- **The playing times.** *Not checked yet.* The arithmetic is tested and the six states of the
  string are pinned, but nothing can see the columns: that the files pane's new column lines up
  and does not squeeze the name out of a narrow pane, that a number appears on a row at the same
  moment its `✓` does, that it is still there after a relaunch, and that a queue row shows
  `2:58 / 3:12` without wrapping in the narrowest of the three panels. Worth doing against a
  real track with a long fade — the point of the number is that it should be visibly shorter
  than the file, and a folder where every row reads the same as its length means the threshold,
  not the display, is what to look at (PLAN §14c).
- **The tempos.** *Not checked yet.* Nothing in the suite has seen a real track: that the numbers
  in a folder of one genre agree with each other and with a tapped foot, that the two-decimal
  column lines up and does not squeeze the name out of a narrow pane or wrap in the narrowest
  queue panel, and that a file with no beat in it — a spoken intro, an ambient wash — shows `--`
  rather than a confident number. Also the cost of the change itself: **every folder prepared by
  an older build has lost its `✓` and needs one more Prepare folder run**, which is the price of
  a mark that means one thing (PLAN §14d, §11c).
- **Correcting one.** *Not checked yet.* The rule is tested and the panel is not: that a
  right-click opens the menu from both panes and never from a `.txt`, that opening and dismissing it
  leaves the files list and every queue scrolled where they were, that **Correct tempo…** is dead
  on a row nothing has scanned, that **Reveal in Explorer** / **Reveal in Finder** opens the
  file's folder with the file selected from both panes, that `/2` then `×2` puts the number back
  exactly, that Cancel,
  Escape and a click outside all leave the row as it was, that **Apply** changes the number in the
  files pane *and* in every queue holding that file at once, that it survives a relaunch and a
  **Clear cache**, and that **Clear tempo corrections** asks first and puts every detected number back
  (PLAN §14d).
- **The tree's menu.** *Not checked yet.* That a right click on a folder opens the menu at the
  pointer, that **Open folder** really opens Explorer / Finder at that folder, and that the menu
  closes on the entry, on a click outside it and on Escape — and what a folder deleted since the
  listing does, since the file manager, not clecta, answers that (PLAN §9, §14d).

- **Narrowing a selection.** *Not checked yet.* The rule (`Click::defers`) is tested and the
  timing is not: that clicking one row of five narrows to it a beat later, that dragging the
  five to a queue does **not** narrow them, that double-clicking one still loads all five, and
  that ⌘A or Escape inside the beat wins over the pending collapse — as does any press, even
  one held on a deck button across the beat and released late (PLAN §9a, Q50, Q53).
- **A loud mix.** *Confirmed* by ear on Windows (2026-11-14), and it is a listening test.
  That with both faders at their usual place a loud master plays as it did before, only
  without the MP3 and Vorbis decoders flattening its peaks; and that with both faders up and
  the crossfader in the middle, two loud tracks together sound pressed down rather than
  crackling or pumping, one fader pulled down brings the other back at once, and one loud
  track alone sounds like itself — the limiter on the mix, at rodio's default settings
  (PLAN Q73).

None of that says anything about **Windows**, which is the shipped target no one has ever
run. CI type-checks it on every push, and type-checking is not running.
