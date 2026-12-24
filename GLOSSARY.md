# clecta

A two-player desktop audio mixer. This glossary is the product's vocabulary, not the
desktop build's: a second front end would inherit every word here unchanged. Decisions
live in `desktop/PLAN.md`, which wins on *why*; this file wins on *which word*. A term
defined in both places is a bug in the plan.

## The players

**Deck**:
One of the two players — its transport, its loaded track, its playhead and its length.
_Avoid_: player. The UI says "Player 1" / "Player 2" because that is the user's word, or a
large 1 and 2 where they are a label, but the type is `Deck`: rodio's playback handle is already called `Player`.

**Decks**:
The two of them with the audio they play through, and what is only true of the pair: the
crossfader, Sync, which deck an unaimed load goes to, the one hand that can be on a record.
_Avoid_: mixer — the mixer is the strip between them, and the gain arithmetic behind it

**Transport**:
A deck's playback state — Empty, Stopped, Playing or Paused.
_Avoid_: state, status

**Transition**:
A change of transport state. Nothing else.
_Avoid_: using it for a handover, which is the other end of the app entirely.

**Playhead**:
Where in the track a deck currently is.
_Avoid_: cursor, position marker

**Rate**:
How fast a deck plays against the track's own speed — 0% to 200%, 100% being the track as
recorded, 0% a pause. It belongs to the deck, not the track: it survives a load, an unload
and a quit.
_Avoid_: speed, pitch — pitch is what the key lock holds still

**Rate slider**:
The control that sets a deck's rate, under its strip. It survives a load the way a fader
does, and the plan says so by comparison — but it is not called one.
_Avoid_: rate fader — a fader is a volume

**Key lock**:
The switch beside the rate slider, labelled *MT/KL* (master tempo / key lock). On, the rate
moves the tempo alone and the key stays put; off, the rate is varispeed.
_Avoid_: master tempo as a second concept — MT and KL are two names for this one switch

**Sync**:
The button beside the rate slider, labelled *Sync.*, that sets the rate once so the deck's
tempo is the other deck's as heard, and, while both play, seeks at most half a beat so the
beats land together. Beats, not bars, and it follows nothing after.
_Avoid_: lock, master — nothing keeps following the other deck

**Nudge**:
One of the two buttons after Sync, `«` and `»`: held, the deck runs 4% slower or faster, and
let go, it is back on the slider's rate. Moves the beats, never the slider.
_Avoid_: pitch bend — with the key lock on, the pitch does not move

**Hold**:
A press on a playing deck's lane in the rhythm band: the record is under the hand until the
release, silent while still and scratched while dragged, then plays on from wherever it was
left. The transport stays Playing throughout. A paused deck's lane can be grabbed and dragged
the same way, silently, to cue it.

**Scratch**:
A playing deck's lane dragged while held: heard as it moves, forwards or backwards, as loud as
it is fast, played from the groove rather than the decoder.
_Avoid_: scrub — a paused deck's silent drag is a cue, and only a playing one scratches
_Avoid_: pause — Pause is the transport button, and a hold does not change the transport

**Varispeed**:
The rate with the key lock off: the track plays faster or slower and its pitch moves with
it, like a record.

**Cue point**:
A place in a track kept to come back to, on one of its four numbered pads. It belongs to the
track, not the deck: loaded in the other player, it is there too.
_Avoid_: cue alone — a cue is a queue; marker, hot cue

**Loop**:
A stretch of the track, from a thirty-second of a beat to 32 beats, that a deck goes round until
it is let out. It belongs to the deck and ends with the track it was made on.
_Avoid_: repeat, which would be a whole track played again

## The queues

**Queue**:
An ordered list of files waiting to be played. There are exactly three.
_Avoid_: playlist, list

**Cue**:
A queue belonging to one deck — what that deck plays next, and no other deck's business.
_Avoid_: cue list; cue point, which is a place in a track

**Shared queue**:
The third queue, taken from by whichever deck runs out first. Labelled *Next up* on screen.
_Avoid_: common, common list

**Handover**:
A queue giving its top track to a deck that has run out. Per queue, a handover is
**whole** or **trimmed** — that choice is the setting (*Whole track* / *Skip blanks* on
screen), and it decides both when the handover fires and where the next track starts.
The type is `Handover`.
_Avoid_: transition, transition setting, handover point — the "point" is not a separate
concept, it falls out of whole-vs-trimmed

**Item**:
One row of a queue: a file, plus whatever has been measured about it.

**Caret**:
The insertion line drawn in a queue to show where a dragged row would land.

## The browser

**Browser**:
The files pane's model — one folder's listing, its filter, its sort and its selection.
_Avoid_: file browser. The pane and the tree together have no single name, and do not
need one.

**Files pane**:
Where the browser is drawn.

**Tree**:
The folder tree beside the files pane. It lists folders; it does not list files.

**Anchor**:
The row a Shift-click measures its range from. Moves on a plain or command press, stays
put for a range.

**Collapse**:
What a plain press on an already-selected row still owes: narrowing the selection to that
row. Deferred to the release and past it, so a drag or a double click can claim the click
first.

**Focus**:
The one list the keyboard is talking to — the files pane or one of the three queues,
whichever had a row pressed in it last. It wears a ring, and ⌘A and Escape act on it and on
no other list.

## What is known about a file

**File**:
Something on disk.

**Track**:
The audio a file contains, once something has read it.

**Scan**:
One decode of one file, yielding its peaks, its trim, its tempo, its key and its rhythm
together. All five or none — there is no half-scanned file.

**Prepare**:
Scanning every file in a folder.

**Prepared**:
A file the cache holds a whole scan for. Shown as a ✓ in the files pane.
_Avoid_: ready, cached

**Ready**:
The facts a prepared file yields — its tempo, its trim and its key. A payload, not a
synonym for prepared.

**Measure**:
Learning a file's numbers, whoever asked for the decode.

**Peaks**:
The envelope a scan produces, drawn as the waveform.

**Trim**:
Where a track's music starts and ends inside the file.

**Edges**:
What finds a trim while a scan runs.

**Music**:
How long a track's music runs — the length of its trim. Labelled *⇥ music* on screen.

**Tempo**:
How fast a track beats. BPM is its unit, not another name for it.
_Avoid_: BPM as the quantity

**Rhythm**:
A track's loudness close up, every 10 ms, and its downbeat — what the rhythm band draws.
_Avoid_: beatgrid as the stored thing — the grid is drawn from the rhythm and the tempo

**Downbeat**:
Where a bar starts: the first beat of four, as the scan guesses it from where the music
accents. Every bar line is a downbeat plus whole bars at the tempo.

**Grid**:
A track's beats and bars — the downbeat, stepped by the tempo, corrected where there is a
correction. The rhythm band draws it, and Sync, the cue points and the loops land on it.

**Key**:
A track's musical key — a root, major or minor — as the scan detects it. Printed with
sharps only and an `m` for minor: `Am`, `F♯`. On a deck's readout it is the key coming
out: transposed by the rate unless the key lock holds it.

**Correction**:
A tempo a person set by hand. Kept in `settings.json` and not in the cache, because
nothing can work it out again.
_Avoid_: edit, override

**Stamp**:
A file's modified time and its length together — what decides whether a cached scan still
describes it.

## The window

**Zone**:
The panel a pointer can leave. Coarser than a drop target: a queue has one zone and as
many targets as it has rows.

**Drag**:
Rows carried from a press to its release — out of the files pane, which copies them, or out
of a queue, which moves them — or files from outside hovering the window. An in-app release
over nothing is a plain click.

**Drop target**:
What a dragged thing would land on if released now — a deck, or one row of a queue.

**Hover ring**:
The outline drawn on the deck a drop would land in.

**Sweep**:
The band that travels across a waveform or a row while its scan is running.

**Rhythm band**:
The full-width box above the decks and the mixer: each deck's rhythm in a lane of its own,
Deck 1 above Deck 2, scrolling past one shared playhead in real time, so beats that line up
are beats that land together.
_Avoid_: top waveform — the waveform is the whole-track strip in a deck

**Fader**:
A deck's own volume.

**Crossfader**:
The one control that trades the two decks against each other.

**Curve**:
The crossfader's shape — how gain divides between the decks across its travel.

**Preset**:
A small button that jumps a fader or the crossfader to a fixed value.

**Notice**:
The one-line message in the status bar. The app's only way of saying something went wrong.
