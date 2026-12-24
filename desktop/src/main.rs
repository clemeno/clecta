//! clecta — a two-player audio mixer. See `PLAN.md` for the design and the decision log.
//!
//! This file is the entry point and nothing else: the application lives in `app`, and
//! every rule worth reading is in the module that owns it.

// No console window behind the app on Windows; the attribute is inert on macOS (PLAN §11).
#![windows_subsystem = "windows"]

mod app;
mod audio;
mod browser;
mod cache;
mod deck;
mod decks; // both decks and the engine they play through: what is only true of the pair
mod drag; // a drag, start to release: what it carries, where it lands, the one indicator
mod focus; // which list ⌘A and Escape are talking to
mod fsio;
mod grid; // a track's beats: how long one is, the nearest, and in step with another's
mod known; // what this run has learned about files, and the door answers arrive through
mod measure; // a file's numbers: from the store when it has them, from the file when not
mod mixer;
mod opus; // the Opus decoder symphonia 0.5 lacks, for WebM
mod paths;
#[cfg(test)]
mod plan; // the facts PLAN.md states that the build can check
mod prepare; // a folder scan in flight: what goes out next, what is out, what came back
mod queue; // one queue: its rows, its selection, its handover rules
mod queues; // the set of three: what is only true of them together
mod select;
mod settings;
mod stretch; // a player's rate, and the file-timeline playhead the player cannot keep itself
mod tree;
mod ui;
mod waveform;

fn main() -> iced::Result {
	app::run()
}
