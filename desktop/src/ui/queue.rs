//! One queue's panel (PLAN §7a): a header that adds, rows that select, and a footer that
//! edits.
//!
//! Three of these are drawn, one under each column of the players row, and they differ only
//! in which `QueueId` they carry — so this is one function and not three, and a rule added
//! here is added to all of them.

use std::collections::BTreeMap;
use std::path::PathBuf;

use iced::widget::{
	Space, button, checkbox, column, container, mouse_area, pick_list, row, scrollable, text,
};
use iced::{Center, Element, Fill, Theme};

use crate::app::Message;
use crate::cache::Ready;
use crate::drag::{DropTarget, Zone};
use crate::queue::{Handover, Queue};
use crate::queues::QueueId;
use crate::ui;

/// One row's height, pinned for the same reason the files pane pins its own (PLAN §9): a
/// queue is a list that can grow, and a row whose height depends on its text is a row whose
/// position cannot be worked out.
const ROW_HEIGHT: f32 = 20.0;

/// How much of a track name fits before it is elided. Narrower than a player's title
/// (`ui/deck.rs`), because three of these share the width two players had.
const NAME_CHARS: usize = 22;

/// The insertion caret's thickness, and the height of the strip past the last row that means
/// "append". The caret is reserved between every pair of rows whether it is lit or not, so
/// showing it never shifts the row under the pointer.
const CARET_HEIGHT: f32 = 2.0;
const TAIL_HEIGHT: f32 = 12.0;

/// The pitch from one row to the next, which is *not* the row's height: every row carries the
/// caret reserved above it, and the pair moves as one. This is the number `visible_rows` needs
/// (PLAN §9) — getting it wrong by two pixels a row is a queue that drifts out of its own
/// scrollbar.
const ROW_PITCH: f32 = ROW_HEIGHT + CARET_HEIGHT;

/// What a drag in flight is doing to *this* queue.
///
/// `None` when nothing is being dragged, which is what turns the rows back into plain rows:
/// `mouse_area` reports every crossing otherwise, and three queues of rows would report a great
/// many. Passed as one value rather than three parameters because all of it arrives together
/// and none of it means anything on its own.
pub struct Dragging {
	/// Where a release would put the row, as the index of the caret it would land above.
	/// `Some` for at most one of the three queues (PLAN §7a).
	pub insertion: Option<usize>,
	/// Whether one of this queue's scroll edges is armed, and which: `true` is the header,
	/// scrolling up.
	pub edge: Option<bool>,
}

/// The three `scrollable`s' names, so an autoscroll can reach one of them from `update`.
///
/// One id per queue, because three panels sharing one would scroll together. Written out as an
/// array rather than built with `format!` because `Id::new` takes a `&'static str` — and
/// indexed by `QueueId::index`, which is the same order everything else about the queues uses.
const SCROLL_IDS: [&str; 3] = ["queue-cue-1", "queue-shared", "queue-cue-2"];

pub fn scroll_id(queue: QueueId) -> iced::advanced::widget::Id {
	iced::advanced::widget::Id::new(SCROLL_IDS[queue.index()])
}

/// One queue, drawn.
///
/// `addable` is what the files pane has selected, if it is something a queue can hold. It is
/// passed in rather than read here because all three panels ask the same question of the same
/// pane, and the answer should be worked out once. `scroll` is how far down the panel is,
/// which the view needs for the same reason the files pane does: to know which rows are worth
/// building (PLAN §9). `focused` is whether ⌘A and Escape mean *this* queue (PLAN §9a).
pub fn view<'a>(
	id: QueueId,
	queue: &'a Queue,
	addable: bool,
	focused: bool,
	scroll: f32,
	tempos: &BTreeMap<PathBuf, f32>,
	dragging: Option<Dragging>,
) -> Element<'a, Message> {
	let insertion = dragging.as_ref().and_then(|drag| drag.insertion);
	let edge = dragging.as_ref().and_then(|drag| drag.edge);
	let held = dragging.is_some();

	let content = column![
		edging(id, header(id, addable), true, held, edge == Some(true)),
		switches(id, queue),
		scrollable(rows(id, queue, held, insertion, scroll, tempos))
			// Or the bar is drawn over the running time, which is the one column flush with
			// this edge (PLAN §9).
			.spacing(ui::SCROLLBAR_GAP)
			.id(scroll_id(id))
			.on_scroll(move |viewport| Message::QueueScrolled(id, viewport.absolute_offset().y))
			.height(Fill),
		edging(id, footer(id, queue), false, held, edge == Some(false)),
	]
	.spacing(4);

	// A cue is its player's, down to the rows picked in it. The panel round it is not: its ring says
	// which list the keyboard means, and looks the same on all four (Q104).
	let panel = container(match id {
		QueueId::Cue(player) => ui::of_player(player, content),
		QueueId::Shared => content.into(),
	})
	.style(move |theme: &Theme| ui::panel_style(theme, focused))
	.padding(6)
	.height(Fill);

	if !held {
		return panel.into();
	}

	// Leaving the panel is what clears the caret. Only the leave is handled here: entering is
	// a row's business, and a panel-level enter would fight the rows for the same pointer.
	mouse_area(panel)
		.on_exit(Message::DragOut(Zone::Queue(id)))
		.into()
}

/// The header and the footer, doubling as the queue's scroll edges while a drag is in flight
/// (PLAN §7a).
///
/// They are the edges rather than two strips of their own for one reason: a strip that only
/// existed during a drag would shift every row the moment the drag began — the same feedback
/// loop the caret avoids by being reserved — and one reserved for ever would cost twenty
/// pixels of every queue to be useful for a second at a time. The header and the footer are
/// already exactly the top and bottom edges of the rows, and mid-drag they have nothing else
/// to do.
///
/// Lit with the same fill a selected row gets, because it answers the same question: this is
/// the thing the pointer is on.
fn edging<'a>(
	id: QueueId,
	body: Element<'a, Message>,
	up: bool,
	dragging: bool,
	armed: bool,
) -> Element<'a, Message> {
	// Wrapped whether or not anything is being dragged, so arming an edge changes its colour
	// and nothing else. A container that appeared with the drag would add its padding to the
	// panel and push every row down two pixels — the same feedback loop the caret is reserved
	// to avoid, and worse, because it would move the rows the moment a drag began.
	let lit = container(body)
		.padding([1, 2])
		.style(move |theme: &Theme| ui::row_style(theme, armed));

	if !dragging {
		return lit.into();
	}

	mouse_area(lit)
		.on_enter(Message::ScrollEdge(id, up, true))
		.on_exit(Message::ScrollEdge(id, up, false))
		.into()
}

/// The queue's name, and the two ways a file from the browser gets into it.
///
/// The add buttons live here rather than in the files pane because there are three queues and
/// two ways in: six buttons in one header would each need a label saying which queue they
/// meant, where a button sitting *on* the queue needs none (PLAN §7a).
fn header(id: QueueId, addable: bool) -> Element<'static, Message> {
	let add = |glyph: &'static str, prepend: bool| {
		button(text(glyph).size(12))
			.padding([1, 5])
			.on_press_maybe(addable.then_some(Message::QueueAdd(id, prepend)))
	};

	row![
		text(id.label()).size(12).width(Fill),
		add("⤒", true),
		add("⤓", false),
	]
	.spacing(4)
	.align_y(Center)
	.into()
}

/// What this queue does when a player runs out of track (PLAN §7a).
///
/// A row of its own between the header and the rows, rather than two more controls in either
/// of them: the header already carries the two add buttons and the footer five edit buttons,
/// and three of these panels share the width two players had. Sitting on the queue is what says
/// *this* queue, which is the whole point of the setting being per queue.
///
/// **Auto-play** goes dead while **Auto-load** is off, because nothing is handed over for it to
/// start — the same "dead rather than absent, and dead for a reason" rule the footer's buttons
/// follow. Dead rather than silently ignored: a ticked box that does nothing is a lie about
/// what the app will do at the end of the track.
/// …and *when* it does it (PLAN §7b), which is the third answer to the same question and
/// therefore sits with the other two rather than in the mixer or in a settings window.
///
/// A `pick_list` rather than a third checkbox, for the reason the crossfader's curve is one:
/// the two positions are not "on" and "off" but two different behaviours, both of which want
/// naming. It goes dead with the other switch for the same reason **Auto-play** does — a queue
/// that hands nothing over has no handover to make.
fn switches(id: QueueId, queue: &Queue) -> Element<'static, Message> {
	let auto_load = queue.auto_load;

	let switch =
		|on: bool, label: &'static str| checkbox(on).label(label).text_size(11).size(12).spacing(4);

	column![
		row![
			switch(auto_load, "Auto-load").on_toggle(move |on| Message::QueueAutoLoad(id, on)),
			switch(queue.auto_play, "Auto-play")
				.on_toggle_maybe(auto_load.then_some(move |on| Message::QueueAutoPlay(id, on))),
		]
		.spacing(10)
		.align_y(Center),
		pick_list(Handover::ALL, Some(queue.handover), move |handover| {
			Message::QueueHandover(id, handover)
		})
		.text_size(11)
		.padding([1, 5])
		.width(Fill),
	]
	.spacing(4)
	.into()
}

/// The tracks, in the order they will play.
///
/// Virtualized exactly like the files pane, and with the same helper (PLAN §9) — a queue is
/// normally tens of rows where a folder is thousands, but "normally" is not a bound, and the
/// arithmetic was already written and already tested. The only difference is the pitch: a
/// queue reserves a caret above every row, so a row is 22 pixels from the next rather than 20.
fn rows<'a>(
	id: QueueId,
	queue: &'a Queue,
	dragging: bool,
	insertion: Option<usize>,
	scroll: f32,
	tempos: &BTreeMap<PathBuf, f32>,
) -> Element<'a, Message> {
	let total = queue.items().len();
	let range = ui::visible_rows(scroll, total, ROW_PITCH, ui::ROWS_BUILT);

	// The rows above and below the window, as their height and nothing else.
	let mut column = column![Space::new().height(range.start as f32 * ROW_PITCH)].width(Fill);

	for (index, item) in queue
		.items()
		.iter()
		.enumerate()
		.skip(range.start)
		.take(range.len())
	{
		let selected = queue.is_selected(index);

		let body = container(
			row![
				// The play order, which is the queue's whole point — without it the top row
				// is only "the one that happens to be first".
				text(format!("{}.", index + 1)).size(11).width(20.0),
				text(ui::elide_middle(&item.name, NAME_CHARS))
					.size(12)
					.width(Fill),
				// Both blank until something has worked them out, rather than placeholders that
				// would flick to numbers a moment later on every row of a freshly opened queue.
				// The tempo leads, because a set is ordered by it before it is timed (PLAN §14d),
				// and the music's own length goes in front of the file's (PLAN §14c) — the number
				// the queue is actually planned against, then the one everything else agrees with.
				text(ui::format_key(item.ready.map(|ready| ready.key))).size(11),
				text(ui::format_tempo(ui::corrected_tempo(
					tempos,
					&item.path,
					item.ready.map(|ready| ready.tempo)
				)))
				.size(11),
				text(ui::format_lengths(
					item.ready.and_then(Ready::music),
					item.duration
				))
				.size(11),
			]
			.spacing(4),
		)
		.padding([0, 4])
		.width(Fill)
		.height(ROW_HEIGHT)
		.align_y(Center)
		.style(move |theme: &Theme| ui::row_style(theme, selected));

		// A press selects and arms a drag; a double click plays it now, jumping the queue.
		let area = mouse_area(body)
			.on_press(Message::QueueSelected(id, index))
			.on_double_click(Message::QueueLoad(id, index))
			// The same menu the files pane opens, on the same rule: a wrong tempo is usually
			// noticed in the queue it is going to be played from (PLAN §14d).
			.on_right_press(Message::QueueMenuOpened(id, index));

		// A whole row is one target and it means *above this row*, so the caret above it is
		// what shows where the drop lands. Attached only while a drag is in flight, like the
		// player panels: `mouse_area` reports every crossing otherwise, and a queue of rows
		// would report a great many.
		let row: Element<'a, Message> = if dragging {
			area.on_enter(Message::DragOver(DropTarget::Row(id, index)))
				.into()
		} else {
			area.into()
		};

		column = column.push(caret(insertion == Some(index))).push(row);
	}

	column = column.push(Space::new().height((total - range.end) as f32 * ROW_PITCH));

	// The tail: the caret past the last row, and the target that means *append*. It is a real
	// strip rather than the empty space below the rows, because empty space inside a
	// `scrollable` is not a widget and cannot be entered — and dropping at the end of a queue
	// is the commonest drop there is. It is also the only target an *empty* queue has.
	let tail = container(Space::new().width(Fill).height(TAIL_HEIGHT));
	let tail: Element<'a, Message> = if dragging {
		mouse_area(tail)
			.on_enter(Message::DragOver(DropTarget::Row(id, total)))
			.into()
	} else {
		tail.into()
	};

	column
		.push(caret(insertion == Some(total)))
		.push(tail)
		.into()
}

/// The line showing where a dropped row would land.
///
/// Drawn between every pair of rows at all times and merely *coloured* when it is the target,
/// so a caret appearing never moves the row under the pointer — which would change the target
/// as a side effect of showing it.
fn caret(lit: bool) -> Element<'static, Message> {
	container(Space::new().width(Fill).height(CARET_HEIGHT))
		.style(move |theme: &Theme| {
			container::Style::default().background(if lit {
				// The same green the drop ring uses, because it answers the same question.
				theme.extended_palette().success.strong.color
			} else {
				iced::Color::TRANSPARENT
			})
		})
		.into()
}

/// Everything that can be done to the selected row: take it out, move it within the queue, or
/// hand it to a neighbour — and how long the whole queue runs for.
///
/// The `←` and `→` sit at the outer edges, facing the queue they send to, so the pair either
/// side of a gap reads as one control *between* two queues rather than two controls belonging
/// to one (PLAN §7a).
fn footer(id: QueueId, queue: &Queue) -> Element<'static, Message> {
	let count = queue.items().len();
	// The ends of the selection, which is what the two arrows are enabled by: a block already
	// touching the top cannot go up, however many rows are in it (PLAN §9a).
	let (first, last) = (queue.first_selected(), queue.last_selected());

	let edit = |glyph: &'static str, message: Option<Message>| {
		button(text(glyph).size(12))
			.padding([1, 5])
			.on_press_maybe(message)
	};

	// Dead rather than absent, and dead for a *reason* each time: nothing selected, already
	// at the top, already at the bottom, or no neighbour in that direction.
	let send = |right: bool| {
		let glyph = if right { "→" } else { "←" };
		let allowed = queue.has_selection() && id.neighbour(right).is_some();
		edit(glyph, allowed.then_some(Message::QueueShift(id, right)))
	};

	let (up, down) = arrows(first, last, count);

	row![
		send(false),
		edit("▲", up.then_some(Message::QueueMove(id, true))),
		edit("▼", down.then_some(Message::QueueMove(id, false))),
		edit(
			"✕",
			queue.has_selection().then_some(Message::QueueRemove(id))
		),
		text(running_time(queue))
			.size(11)
			.width(Fill)
			.align_x(iced::Right),
		send(true),
	]
	.spacing(3)
	.align_y(Center)
	.into()
}

/// Whether the `▲` and the `▼` have anywhere to go (PLAN §9a).
///
/// The ends of the selection decide it, not its size: a block already touching the top cannot
/// go up however many rows are in it, and one row in the middle of a hundred can go both ways.
/// `None` for either end means nothing is selected, which is both arrows dead.
///
/// Its own function because both halves are an off-by-one against a boundary — `> 0` at one end
/// and `+ 1 < count` at the other — and an arrow that is live one row too far moves a block off
/// the end of the queue it is in.
fn arrows(first: Option<usize>, last: Option<usize>, count: usize) -> (bool, bool) {
	(
		first.is_some_and(|index| index > 0),
		last.is_some_and(|index| index + 1 < count),
	)
}

/// How many tracks, and how long they run for.
///
/// The `+` is the honest part: a queue whose rows are still being measured, or that holds a
/// file the decoder could give no length for, adds up to *at least* this much. A running time
/// exists to be planned against, so one that quietly leaves rows out is worse than one that
/// says it is still counting.
fn running_time(queue: &Queue) -> String {
	let count = queue.items().len();
	if count == 0 {
		return String::new();
	}

	let (total, whole) = queue.total();
	format!(
		"{count} · {}{}",
		ui::format_clock(total),
		if whole { "" } else { "+" }
	)
}

/// The two things in this file that are arithmetic rather than widgets. The rows' own
/// virtualization is tested where the helper lives (`ui/mod.rs`).
#[cfg(test)]
mod tests {
	use super::*;
	use std::path::PathBuf;
	use std::time::Duration;

	#[test]
	fn an_arrow_is_dead_at_the_end_it_is_pointing_at() {
		// Arrange / Act / Assert: nothing selected is both dead — there is nothing to move.
		assert_eq!(arrows(None, None, 4), (false, false), "no selection");

		// One row in the middle can go either way; the two at the ends can go one way each.
		assert_eq!(arrows(Some(1), Some(1), 4), (true, true), "the middle");
		assert_eq!(arrows(Some(0), Some(0), 4), (false, true), "the top row");
		assert_eq!(arrows(Some(3), Some(3), 4), (true, false), "the last row");

		// A block is decided by its ends, not its size: one already touching the top cannot go
		// up however many rows are in it (PLAN §9a).
		assert_eq!(
			arrows(Some(0), Some(2), 4),
			(false, true),
			"a block at the top"
		);
		assert_eq!(
			arrows(Some(1), Some(3), 4),
			(true, false),
			"a block at the end"
		);
		assert_eq!(
			arrows(Some(0), Some(3), 4),
			(false, false),
			"the whole queue"
		);

		// The single row of a single-row queue, which is where an off-by-one would show first.
		assert_eq!(arrows(Some(0), Some(0), 1), (false, false), "the only row");
	}

	#[test]
	fn a_running_time_says_when_it_is_still_counting() {
		// Arrange
		let mut queue = Queue::from_paths(vec![PathBuf::from("/m/a.mp3")]);

		// Act / Assert: an empty queue says nothing at all — a `0 · 0:00` in every empty panel
		// is three pieces of furniture saying there is nothing there.
		assert_eq!(running_time(&Queue::default()), "");

		// Measured or not, the count is right; the `+` is what changes.
		assert_eq!(running_time(&queue), "1 · 0:00+", "not measured yet");

		queue.measured(
			&PathBuf::from("/m/a.mp3"),
			Some(Duration::from_secs(215)),
			None,
		);
		assert_eq!(running_time(&queue), "1 · 3:35", "measured");
	}
}
