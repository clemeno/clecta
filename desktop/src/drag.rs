//! A drag, start to release (PLAN §10, §7a): what is being carried, where a release would land,
//! the one indicator that says so, and the queue edge a drag is scrolling.
//!
//! The rules were four fields of the app and eleven arms of `update`, and they were the half of
//! the app that had always broken here — two indicators lit at once, a leave wiping a newer
//! enter, a queue scrolling on after the release. They live behind one value now, the way the
//! collapse does since Q58, so each of them is a test rather than a thing to try by hand. What a
//! landing *does* — load a player, move rows, cancel the collapse — stays with the app, which
//! owns the players and the queues; this module only says where it landed.

use crate::deck::DeckId;
use crate::queue::Item;
use crate::queues::{QueueId, Queues};
use std::path::PathBuf;

/// Where a release would put what is being dragged (PLAN §10, §7a).
///
/// One type for both kinds of destination, so the hover is one field and the rules about what
/// beats what live in one `match` rather than in two flags that can both be set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
	/// Load it into this player, now.
	Player(DeckId),
	/// Put it in this queue, **above** this row. `index == len` is past the last row, which is
	/// the one index that names no row — the caret sits between rows, not on them.
	Row(QueueId, usize),
}

/// The panel a pointer can leave, which is coarser than what it can land on: a queue has as
/// many targets as it has rows, but leaving it is one event.
///
/// Leaving is separate from entering because the two arrive in an order nothing guarantees.
/// A leave that only clears *its own* zone cannot wipe an enter that has already landed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
	Player(DeckId),
	Queue(QueueId),
}

impl DropTarget {
	/// The panel this target sits in, which is what a pointer leaves.
	fn zone(self) -> Zone {
		match self {
			DropTarget::Player(id) => Zone::Player(id),
			DropTarget::Row(queue, _) => Zone::Queue(queue),
		}
	}
}

/// What an in-app drag is carrying, and where it came from.
///
/// A whole selection rather than one row (PLAN §9a), in the order the rows are on screen — so a
/// drop puts them down in the order they were looked at. `from` is one queue and the rows inside
/// it, because a drag starts with a press and a press is in one panel — and it is the whole
/// difference between a copy and a move: a drag out of the files pane leaves the file where it
/// is, and a drag out of a queue takes the rows with it.
#[derive(Debug, Clone)]
pub struct Carried {
	pub items: Vec<Item>,
	pub from: Option<(QueueId, Vec<usize>)>,
}

impl Carried {
	/// Whether the rows this was carried out of still hold what was carried (Q80).
	///
	/// A queue can change under a drag: a track ending mid-drag hands its queue's top row over,
	/// which renumbers every row below it, and rows taken by their old numbers would then be
	/// other tracks — moved, doubled or lost without a word. Checked by path, the same way the
	/// delayed click proves its index still names its row (Q50). True from the files pane, which
	/// takes nothing out.
	pub fn still_in(&self, queues: &Queues) -> bool {
		match &self.from {
			None => true,
			Some((queue, rows)) => {
				let queue = queues.get(*queue);
				rows.len() == self.items.len()
					&& rows
						.iter()
						.zip(&self.items)
						.all(|(&row, item)| queue.holds(row, &item.path))
			}
		}
	}
}

/// Everything a drag in flight has to remember, in-app and from outside alike.
#[derive(Debug, Default)]
pub struct Drag {
	/// What an in-app drag is carrying. Armed by a press on a media row and taken by the
	/// release, so a plain click is a drag that landed on nothing.
	carried: Option<Carried>,
	/// Where the pointer is, of the places a release could land. Only ever reported while a
	/// drag is armed, because that is the only time the panels are drop targets at all.
	hover: Option<DropTarget>,
	/// Whether files from outside are hovering the window right now.
	files: bool,
	/// The queue whose edge a drag is resting on, and whether it is the top one. `None` at
	/// rest, which is what gates the timer that does the scrolling.
	edge: Option<(QueueId, bool)>,
	/// An OS drop whose files are still arriving: where it lands, and the files so far.
	dropping: Option<(Option<DropTarget>, Vec<PathBuf>)>,
}

impl Drag {
	/// Start carrying a selection, or nothing when the press selected nothing that can be
	/// carried — a press on a folder, say, still arms nothing.
	pub fn arm(&mut self, items: Vec<Item>, from: Option<(QueueId, Vec<usize>)>) {
		self.carried = (!items.is_empty()).then_some(Carried { items, from });
	}

	/// Stop carrying without landing: the rows have already gone somewhere else, as when the
	/// press that armed this was the first half of a double click that played them.
	///
	/// Everything goes, as on a release: once nothing is armed the panels stop being drop
	/// targets and the edges stop existing, so nothing would ever report the pointer leaving
	/// them, and a scroll left running would run for ever.
	pub fn disarm(&mut self) {
		self.release();
	}

	/// The pointer has left the window with a drag in flight (Q92): what it carries, handed
	/// over to become a drag out, and everything cleared as on a release — the button will come
	/// up in Explorer or the Finder, and this app will never hear it.
	pub fn leave(&mut self) -> Option<Carried> {
		self.edge = None;
		self.hover = None;
		self.carried.take()
	}

	/// Whether something is being aimed — an in-app drag, or files from outside hovering —
	/// which is what makes the panels drop targets (PLAN §10, Q91).
	pub fn is_aiming(&self) -> bool {
		self.carried.is_some() || self.files
	}

	/// The pointer has entered a place a release could land. Heard only while something is
	/// aimed: a target that reports late, after its drop has landed, would otherwise leave a
	/// hover behind for the next plain click to land on.
	pub fn over(&mut self, target: DropTarget) {
		if self.is_aiming() {
			self.hover = Some(target);
		}
	}

	/// The pointer has left a panel. Compared rather than merely cleared: every panel sees the
	/// same cursor move, and the one being left is not always the one reported first.
	pub fn out(&mut self, zone: Zone) {
		if self.hover.is_some_and(|target| target.zone() == zone) {
			self.hover = None;
		}
	}

	/// The pointer has entered or left one of a queue's two edges. The same shape as `out`,
	/// for the same reason: a leave clears only the edge it is actually about.
	pub fn edge(&mut self, queue: QueueId, up: bool, entering: bool) {
		if entering {
			self.edge = Some((queue, up));
		} else if self.edge == Some((queue, up)) {
			self.edge = None;
		}
	}

	/// The queue a drag is scrolling, and whether upwards.
	pub fn scrolling(&self) -> Option<(QueueId, bool)> {
		self.edge
	}

	/// Files from outside have started or stopped hovering the window. Leaving takes the hover
	/// and the edge with it, as a release does: the targets go when the files do, so none of
	/// them would report the pointer leaving.
	pub fn files_hovered(&mut self, hovering: bool) {
		self.files = hovering;
		if !hovering && self.carried.is_none() {
			self.hover = None;
			self.edge = None;
		}
	}

	/// One file of an OS drop has arrived (PLAN §10, Q90). winit sends a drop as one event per
	/// file with nothing after the last, so the files are gathered here and the app lands the
	/// lot once they stop coming (`take_drop`). The first of a burst takes the hover flag and
	/// fixes where the drop lands — what the pointer is over, or `None` for the idle player —
	/// and every later file of it joins.
	///
	/// `ponytail:` this leans on the hover arriving before the drop, which is the only burst
	/// boundary the event stream has. True on macOS and Windows (checked in winit's
	/// `performDragOperation:` and `IDropTarget::Drop`, neither of which cancels the hover
	/// first). A platform that skipped the hover would land every file as one drop until the
	/// burst was taken, which is still the right answer for one drop.
	pub fn file_dropped(&mut self, path: PathBuf) {
		let first = std::mem::take(&mut self.files);
		match &mut self.dropping {
			Some((_, paths)) if !first => paths.push(path),
			_ => {
				self.edge = None;
				self.dropping = Some((self.hover.take(), vec![path]));
			}
		}
	}

	/// Whether an OS drop is still arriving, which is what keeps its settle timer alive.
	pub fn is_dropping(&self) -> bool {
		self.dropping.is_some()
	}

	/// The OS drop gathered so far, now that its files have stopped coming: where it lands —
	/// `None` for the idle player — and what was dropped, as dropped.
	pub fn take_drop(&mut self) -> Option<(Option<DropTarget>, Vec<PathBuf>)> {
		self.dropping.take()
	}

	/// The player a release would land on right now, given the one an unaimed load would pick.
	/// Exactly one or none, or the ring would promise aiming the app cannot do.
	pub fn ring(&self, idle: DeckId) -> Option<DeckId> {
		match self.hover {
			// Aimed at a player, from inside or from outside (Q91): that one.
			Some(DropTarget::Player(id)) if self.is_aiming() => Some(id),
			// A drag headed for a *queue* lights no player — the caret there is showing where
			// it goes, and two indicators at once would each be half a lie.
			Some(DropTarget::Row(..)) => None,
			// Files from outside over no target land on the idle player, so the ring says so
			// before the release rather than after it (PLAN §10).
			_ if self.files => Some(idle),
			_ => None,
		}
	}

	/// Where a release would put the carried rows in this queue, if that is where they are
	/// headed. `None` at rest and for the queues the pointer is not over, so exactly one caret
	/// is ever drawn — the same "one indicator, and it tells the truth" rule as the ring.
	pub fn caret(&self, queue: QueueId) -> Option<usize> {
		match self.hover {
			Some(DropTarget::Row(id, index)) if id == queue && self.is_aiming() => Some(index),
			_ => None,
		}
	}

	/// The button has come up: where what was carried lands, or `None` for a release that
	/// carried nothing or landed on nothing — both a plain click.
	///
	/// Everything is cleared, whatever the release was over, so nothing is left armed behind a
	/// drag the user thought better of. The edge too, rather than left to a leave: the edges
	/// only exist while a drag is in flight, so releasing *on* one destroys the widget that would
	/// have reported the pointer leaving it, and the queue would scroll for ever (PLAN §7a).
	pub fn release(&mut self) -> Option<(DropTarget, Carried)> {
		self.edge = None;
		let target = self.hover.take();
		let carried = self.carried.take();
		target.zip(carried)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::path::PathBuf;

	fn rows() -> Vec<Item> {
		vec![Item::new(PathBuf::from("/m/a.mp3"))]
	}

	/// A drag armed from the files pane, which is enough for every rule here: where it came
	/// from only matters to what the app does with the landing.
	fn armed() -> Drag {
		let mut drag = Drag::default();
		drag.arm(rows(), None);
		drag
	}

	const CUE: QueueId = QueueId::Cue(DeckId::One);

	#[test]
	fn a_press_on_nothing_carriable_arms_nothing() {
		// Arrange
		let mut drag = Drag::default();

		// Act
		drag.arm(Vec::new(), None);

		// Assert
		assert!(!drag.is_aiming());
	}

	#[test]
	fn exactly_one_indicator_shows_where_a_release_would_land() {
		// Arrange
		let mut drag = armed();

		// Act / Assert: over a row, the caret in that queue and no ring.
		drag.over(DropTarget::Row(CUE, 2));
		assert_eq!(drag.caret(CUE), Some(2));
		assert_eq!(drag.caret(QueueId::Shared), None);
		assert_eq!(drag.ring(DeckId::Two), None);

		// Act / Assert: over a player, its ring and no caret anywhere.
		drag.over(DropTarget::Player(DeckId::One));
		assert_eq!(drag.ring(DeckId::Two), Some(DeckId::One));
		assert_eq!(drag.caret(CUE), None);
	}

	#[test]
	fn a_leave_reported_late_does_not_wipe_the_newer_enter() {
		// Arrange: the pointer goes from the cue to the player, and the player's enter is
		// reported before the cue's leave.
		let mut drag = armed();
		drag.over(DropTarget::Row(CUE, 0));
		drag.over(DropTarget::Player(DeckId::One));

		// Act
		drag.out(Zone::Queue(CUE));

		// Assert
		assert_eq!(drag.ring(DeckId::Two), Some(DeckId::One));
	}

	#[test]
	fn a_leave_of_the_panel_hovered_clears_it() {
		// Arrange
		let mut drag = armed();
		drag.over(DropTarget::Row(CUE, 0));

		// Act
		drag.out(Zone::Queue(CUE));

		// Assert
		assert_eq!(drag.caret(CUE), None);
		assert!(drag.release().is_none(), "a release now lands on nothing");
	}

	#[test]
	fn files_from_outside_ring_the_idle_player_with_nothing_armed() {
		// Arrange
		let mut drag = Drag::default();

		// Act
		drag.files_hovered(true);

		// Assert
		assert_eq!(drag.ring(DeckId::Two), Some(DeckId::Two));
	}

	/// Files from outside are aimed like an in-app drag once the pointer can be asked for
	/// (Q91): over a player its ring, over a row the caret, over nothing the idle player.
	#[test]
	fn files_from_outside_light_what_the_pointer_is_over() {
		// Arrange
		let mut drag = Drag::default();
		drag.files_hovered(true);

		// Act / Assert: over Player 1 while Player 2 is the idle one.
		drag.over(DropTarget::Player(DeckId::One));
		assert_eq!(drag.ring(DeckId::Two), Some(DeckId::One));

		// Act / Assert: over a row, the caret and no ring.
		drag.over(DropTarget::Row(CUE, 1));
		assert_eq!(drag.caret(CUE), Some(1));
		assert_eq!(drag.ring(DeckId::Two), None);

		// Act / Assert: off the queue, back to the idle player.
		drag.out(Zone::Queue(CUE));
		assert_eq!(drag.ring(DeckId::Two), Some(DeckId::Two));

		// Act / Assert: dropped there, the drop lands on what the pointer was over.
		drag.over(DropTarget::Player(DeckId::One));
		drag.file_dropped(PathBuf::from("/m/a.mp3"));
		assert_eq!(
			drag.take_drop(),
			Some((
				Some(DropTarget::Player(DeckId::One)),
				vec![PathBuf::from("/m/a.mp3")]
			))
		);
	}

	/// A target can report the pointer after its drop has landed — the files are gone and the
	/// cursor is iced's stale one again. Heard then, it would leave a hover for the next plain
	/// click to land on; and files leaving the window take the hover with them.
	#[test]
	fn a_hover_exists_only_while_something_is_aimed() {
		// Arrange
		let mut drag = Drag::default();

		// Act / Assert: nothing aimed, so a report is ignored.
		drag.over(DropTarget::Player(DeckId::One));
		drag.arm(rows(), None);
		assert!(drag.release().is_none(), "a click lands on nothing");

		// Act / Assert: files hover a player, then leave the window.
		drag.files_hovered(true);
		drag.over(DropTarget::Player(DeckId::One));
		drag.files_hovered(false);
		assert_eq!(drag.ring(DeckId::Two), None);
		drag.arm(rows(), None);
		assert!(drag.release().is_none(), "the hover went with the files");
	}

	#[test]
	fn nothing_is_ringed_or_careted_at_rest() {
		// Arrange: a hover with nothing armed, which the panels never report, but a stale one
		// must still draw nothing.
		let mut drag = Drag::default();

		// Act
		drag.over(DropTarget::Row(CUE, 0));

		// Assert
		assert_eq!(drag.caret(CUE), None);
		assert_eq!(drag.ring(DeckId::One), None);
	}

	#[test]
	fn the_files_of_one_os_drop_land_together_and_the_next_drop_is_its_own() {
		// Arrange
		let mut drag = Drag::default();
		drag.files_hovered(true);

		// Act: one drop of two files, taken; then another drop of one.
		drag.file_dropped(PathBuf::from("/m/a.mp3"));
		drag.file_dropped(PathBuf::from("/m/b.mp3"));
		assert_eq!(drag.ring(DeckId::One), None, "the ring goes with the drop");
		let first = drag.take_drop();
		drag.files_hovered(true);
		drag.file_dropped(PathBuf::from("/m/c.mp3"));
		let second = drag.take_drop();

		// Assert: two drops, each whole, neither aimed — so both go to the idle player.
		assert_eq!(
			first,
			Some((
				None,
				vec![PathBuf::from("/m/a.mp3"), PathBuf::from("/m/b.mp3")]
			))
		);
		assert_eq!(second, Some((None, vec![PathBuf::from("/m/c.mp3")])));
		assert!(!drag.is_dropping());
	}

	#[test]
	fn a_release_lands_what_was_carried_and_clears_everything() {
		// Arrange: carried over a row, resting on that queue's bottom edge.
		let mut drag = Drag::default();
		drag.arm(rows(), Some((QueueId::Shared, vec![0])));
		drag.over(DropTarget::Row(CUE, 3));
		drag.edge(CUE, false, true);

		// Act
		let landing = drag.release();

		// Assert
		let (target, carried) = landing.expect("a landing");
		assert_eq!(target, DropTarget::Row(CUE, 3));
		assert_eq!(carried.from, Some((QueueId::Shared, vec![0])));
		assert!(!drag.is_aiming());
		assert_eq!(
			drag.scrolling(),
			None,
			"released on an edge, the scrolling stops"
		);
		assert_eq!(drag.caret(CUE), None);
	}

	/// A drag that leaves the window hands what it carries to the drag out, and leaves nothing
	/// behind: the release happens in another app, so nothing here would clear it (Q92).
	#[test]
	fn leaving_the_window_hands_the_drag_over_and_clears_everything() {
		// Arrange: carrying a row, resting on a queue's edge over a row.
		let mut drag = armed();
		drag.over(DropTarget::Row(CUE, 0));
		drag.edge(CUE, true, true);

		// Act
		let carried = drag.leave();

		// Assert
		assert_eq!(carried.map(|carried| carried.items.len()), Some(1));
		assert!(!drag.is_aiming());
		assert_eq!(drag.scrolling(), None);
		assert!(drag.leave().is_none(), "a second exit carries nothing");
	}

	#[test]
	fn a_release_over_nothing_is_a_plain_click_and_disarms() {
		// Arrange
		let mut drag = armed();

		// Act
		let landing = drag.release();

		// Assert
		assert!(landing.is_none());
		assert!(!drag.is_aiming());
	}

	#[test]
	fn leaving_one_edge_does_not_stop_the_scroll_at_another() {
		// Arrange: from the cue's bottom edge onto the shared queue's top edge, the enter
		// reported first.
		let mut drag = armed();
		drag.edge(CUE, false, true);
		drag.edge(QueueId::Shared, true, true);

		// Act
		drag.edge(CUE, false, false);

		// Assert
		assert_eq!(drag.scrolling(), Some((QueueId::Shared, true)));
	}

	#[test]
	fn disarming_stops_the_scroll_with_the_drag() {
		// Arrange: a drag resting on an edge when the double click that armed it plays its rows.
		let mut drag = armed();
		drag.edge(CUE, true, true);

		// Act
		drag.disarm();

		// Assert
		assert!(!drag.is_aiming());
		assert_eq!(drag.scrolling(), None);
	}

	/// Cue 1 holding these files, the other two queues empty.
	fn cue(names: &[&str]) -> Queues {
		let paths = names.iter().map(|name| PathBuf::from("/m").join(name));
		Queues::restored([
			crate::queue::Queue::from_paths(paths.collect()),
			Default::default(),
			Default::default(),
		])
	}

	#[test]
	fn rows_renumbered_under_the_drag_are_no_longer_what_was_carried() {
		// Arrange: `c` and `d` carried out of Cue 1 — rows 2 and 3 at the press.
		let mut queues = cue(&["a.mp3", "b.mp3", "c.mp3", "d.mp3", "e.mp3"]);
		let carried = Carried {
			items: ["c.mp3", "d.mp3"]
				.map(|name| Item::new(PathBuf::from("/m").join(name)))
				.to_vec(),
			from: Some((CUE, vec![2, 3])),
		};
		assert!(carried.still_in(&queues), "nothing has changed yet");

		// Act: the track playing ends, and the cue hands its top row over mid-drag.
		queues.get_mut(CUE).take_next();

		// Assert: rows 2 and 3 are `d` and `e` now, so taking them would move the wrong tracks.
		assert!(!carried.still_in(&queues));
	}

	#[test]
	fn a_drag_from_the_files_pane_takes_nothing_out_and_is_always_still_in() {
		// Arrange
		let queues = cue(&[]);
		let carried = Carried {
			items: rows(),
			from: None,
		};

		// Act / Assert
		assert!(carried.still_in(&queues));
	}
}
