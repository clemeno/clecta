//! Where the pointer is, for the two things a `mouse_area` cannot say (PLAN §6, §10, §14d).
//!
//! iced's press messages carry no position: `mouse_area::on_right_press` takes a `Message`,
//! not a function of one, so a row that is right-clicked can say *which row* and nothing
//! about where on screen it was. The obvious fix — a cursor subscription — is the one thing
//! §6 refuses to leave switched on, because it publishes on every mouse move in the app and
//! every message rebuilds every row of the files pane.
//!
//! So the position comes from a *widget* instead. `watch` wraps the whole window in one
//! widget whose first job is to notice a right press and publish the cursor's position with
//! it. Nothing is published while the pointer merely moves, so the app is exactly as idle as
//! it was before this file existed — and the answer is exact rather than derived from
//! layout arithmetic the app does not have.
//!
//! Its second job is a file dragged in from outside (Q91). The OS owns the pointer for the
//! whole drag and sends the window no moves, and winit throws away the position its drop
//! target is handed, so iced's cursor sits wherever it was before the drag came in. While
//! files hover, this widget asks the OS where the pointer is (`os_cursor`), about thirty
//! times a second, and hands that to everything under it as the cursor. Every `mouse_area`
//! drop target then lights and leaves exactly as it does for an in-app drag, with no code of
//! its own. A dropped file is published from here too, *after* the targets have seen the
//! pointer where it was let go, so the app always knows what the drop landed on before it
//! hears the drop.
//!
//! The app's second custom widget, and the smaller of the two: `ui/waveform.rs` draws, this
//! one only listens, so `layout`, `draw` and the rest forward straight to the child.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::time::{Duration, Instant};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector, mouse, window};
use std::path::PathBuf;

/// How often the pointer is asked for while files from outside hover: smooth enough for a
/// ring to follow it, and no faster, since every ask is a redraw of the window.
const POLL: Duration = Duration::from_millis(33);

/// The window, plus a listener for what a `mouse_area` cannot describe.
pub struct Watched<'a, Message, Renderer> {
	content: Element<'a, Message, Theme, Renderer>,
	pressed: Box<dyn Fn(Point) -> Message + 'a>,
	dropped: Box<dyn Fn(PathBuf) -> Message + 'a>,
	left: Box<dyn Fn() -> Message + 'a>,
}

/// What the widget remembers between events: whether files from outside are hovering, where
/// the OS last said the pointer was, and whether the pointer is outside the window.
#[derive(Debug, Default)]
struct State {
	files: bool,
	at: Option<Point>,
	outside: bool,
}

impl State {
	/// The cursor everything under the widget should see: the OS's answer during a drag from
	/// outside, iced's own the rest of the time.
	fn cursor(&self, cursor: mouse::Cursor) -> mouse::Cursor {
		match self.at {
			Some(at) if self.files => mouse::Cursor::Available(at),
			_ => cursor,
		}
	}
}

/// Wrap `content` so that every right press in it publishes where the pointer was, every
/// file dropped on it from outside is published once what it landed on has been told, and
/// the pointer leaving the window is published once per exit — which is where an in-app drag
/// becomes a drag out (Q92).
///
/// One instance, at the root: a wrapper per row would be four hundred widgets to answer a
/// question one can answer, and the root sees every press in the window anyway.
pub fn watch<'a, Message, Renderer>(
	content: impl Into<Element<'a, Message, Theme, Renderer>>,
	pressed: impl Fn(Point) -> Message + 'a,
	dropped: impl Fn(PathBuf) -> Message + 'a,
	left: impl Fn() -> Message + 'a,
) -> Element<'a, Message, Theme, Renderer>
where
	Message: 'a,
	Renderer: renderer::Renderer + 'a,
{
	Element::new(Watched {
		content: content.into(),
		pressed: Box::new(pressed),
		dropped: Box::new(dropped),
		left: Box::new(left),
	})
}

impl<Message, Renderer> Widget<Message, Theme, Renderer> for Watched<'_, Message, Renderer>
where
	Renderer: renderer::Renderer,
{
	fn tag(&self) -> tree::Tag {
		tree::Tag::of::<State>()
	}

	fn state(&self) -> tree::State {
		tree::State::new(State::default())
	}

	fn children(&self) -> Vec<Tree> {
		vec![Tree::new(&self.content)]
	}

	fn diff(&self, tree: &mut Tree) {
		tree.diff_children(std::slice::from_ref(&self.content));
	}

	fn size(&self) -> Size<Length> {
		self.content.as_widget().size()
	}

	fn layout(
		&mut self,
		tree: &mut Tree,
		renderer: &Renderer,
		limits: &layout::Limits,
	) -> layout::Node {
		self.content
			.as_widget_mut()
			.layout(&mut tree.children[0], renderer, limits)
	}

	/// The position goes out **before** the child is given the event, which is the whole
	/// contract of this widget: the row's own `RowMenuOpened` is published by a `mouse_area`
	/// underneath, so publishing first is what guarantees the app knows where the press was
	/// by the time it hears which row was pressed. Ordering hazards between two messages of
	/// one gesture are what Q53 cost, and this one is settled here rather than guessed at
	/// in `update`. A dropped file goes the other way, *after* the child, for the same reason:
	/// the target under the pointer has to have said so first.
	///
	/// The event is deliberately not captured: this widget answers a question, it does not
	/// claim the press. Everything under it still sees it.
	fn update(
		&mut self,
		tree: &mut Tree,
		event: &Event,
		layout: Layout<'_>,
		cursor: mouse::Cursor,
		renderer: &Renderer,
		clipboard: &mut dyn Clipboard,
		shell: &mut Shell<'_, Message>,
		viewport: &Rectangle,
	) {
		let state = tree.state.downcast_mut::<State>();
		match event {
			Event::Window(window::Event::FileHovered(_)) => state.files = true,
			Event::Window(window::Event::FilesHoveredLeft) => *state = State::default(),
			_ => {}
		}
		// Leaving the window, once per exit. winit says `CursorLeft` on Windows even with the
		// button held, and a held drag keeps sending moves from outside the window, so either
		// will do; the viewport is the window, which the content's own bounds may not be.
		let outside = match event {
			Event::Mouse(mouse::Event::CursorLeft) => Some(true),
			Event::Mouse(mouse::Event::CursorEntered) => Some(false),
			Event::Mouse(mouse::Event::CursorMoved { position }) => {
				Some(!viewport.contains(*position))
			}
			_ => None,
		};
		if let Some(outside) = outside {
			if outside && !state.outside {
				shell.publish((self.left)());
			}
			state.outside = outside;
		}
		if state.files {
			if let Some(at) = os_cursor() {
				state.at = Some(at);
			}
			// Nothing else would come: the OS sends the window no events during the drag, so
			// the next ask has to be a redraw this widget books for itself.
			shell.request_redraw_at(Instant::now() + POLL);
		}
		let cursor = state.cursor(cursor);

		if matches!(
			event,
			Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
		) && let Some(position) = cursor.position()
		{
			shell.publish((self.pressed)(position));
		}

		self.content.as_widget_mut().update(
			&mut tree.children[0],
			event,
			layout,
			cursor,
			renderer,
			clipboard,
			shell,
			viewport,
		);

		if let Event::Window(window::Event::FileDropped(path)) = event {
			shell.publish((self.dropped)(path.clone()));
			// The drop is over; every later file of it is published the same way, and the
			// cursor goes back to iced's.
			*tree.state.downcast_mut::<State>() = State::default();
		}
	}

	fn operate(
		&mut self,
		tree: &mut Tree,
		layout: Layout<'_>,
		renderer: &Renderer,
		operation: &mut dyn Operation,
	) {
		self.content
			.as_widget_mut()
			.operate(&mut tree.children[0], layout, renderer, operation);
	}

	fn mouse_interaction(
		&self,
		tree: &Tree,
		layout: Layout<'_>,
		cursor: mouse::Cursor,
		viewport: &Rectangle,
		renderer: &Renderer,
	) -> mouse::Interaction {
		self.content.as_widget().mouse_interaction(
			&tree.children[0],
			layout,
			tree.state.downcast_ref::<State>().cursor(cursor),
			viewport,
			renderer,
		)
	}

	fn draw(
		&self,
		tree: &Tree,
		renderer: &mut Renderer,
		theme: &Theme,
		style: &renderer::Style,
		layout: Layout<'_>,
		cursor: mouse::Cursor,
		viewport: &Rectangle,
	) {
		self.content.as_widget().draw(
			&tree.children[0],
			renderer,
			theme,
			style,
			layout,
			tree.state.downcast_ref::<State>().cursor(cursor),
			viewport,
		);
	}

	fn overlay<'b>(
		&'b mut self,
		tree: &'b mut Tree,
		layout: Layout<'b>,
		renderer: &Renderer,
		viewport: &Rectangle,
		translation: Vector,
	) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
		self.content.as_widget_mut().overlay(
			&mut tree.children[0],
			layout,
			renderer,
			viewport,
			translation,
		)
	}
}

/// Where the pointer is over this app's window, in the window's logical pixels — the units
/// iced lays out in — or `None` when it is over no window of this app.
///
/// Windows: the screen position, the window under it if it is this process's, and that
/// window's client coordinates, scaled from the physical pixels Win32 counts in by the
/// window's own DPI, which is the scale winit gives iced.
#[cfg(windows)]
fn os_cursor() -> Option<Point> {
	use windows_sys::Win32::Foundation::POINT;
	use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
	use windows_sys::Win32::System::Threading::GetCurrentProcessId;
	use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
	use windows_sys::Win32::UI::WindowsAndMessaging::{
		GA_ROOT, GetAncestor, GetCursorPos, GetWindowThreadProcessId, WindowFromPoint,
	};

	// SAFETY: each call is handed a valid pointer to a local or a window handle the previous
	// call returned; none keeps anything past its return.
	unsafe {
		let mut point = POINT { x: 0, y: 0 };
		if GetCursorPos(&mut point) == 0 {
			return None;
		}
		let window = GetAncestor(WindowFromPoint(point), GA_ROOT);
		if window.is_null() {
			return None;
		}
		let mut process = 0;
		GetWindowThreadProcessId(window, &mut process);
		if process != GetCurrentProcessId() || ScreenToClient(window, &mut point) == 0 {
			return None;
		}
		let scale = GetDpiForWindow(window) as f32 / 96.0;
		(scale > 0.0).then(|| Point::new(point.x as f32 / scale, point.y as f32 / scale))
	}
}

/// macOS: the screen position, the window under it if it is this app's, and that position in
/// the window's content view — in points, which is what iced lays out in. AppKit's y runs
/// upwards unless the view says it is flipped.
#[cfg(target_os = "macos")]
fn os_cursor() -> Option<Point> {
	use objc2::MainThreadMarker;
	use objc2_app_kit::{NSApplication, NSEvent, NSWindow};

	let mtm = MainThreadMarker::new()?;
	let screen = NSEvent::mouseLocation();
	let number = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(screen, 0, mtm);
	// Another app's window answers `None` here: only this app's windows have numbers it knows.
	let window = NSApplication::sharedApplication(mtm).windowWithWindowNumber(number)?;
	let view = window.contentView()?;
	let local = view.convertPoint_fromView(window.convertPointFromScreen(screen), None);
	let y = if view.isFlipped() {
		local.y
	} else {
		view.bounds().size.height - local.y
	};
	Some(Point::new(local.x as f32, y as f32))
}

/// Nowhere else to ask: a drop from outside then lands on the idle player, as it always did.
#[cfg(not(any(windows, target_os = "macos")))]
fn os_cursor() -> Option<Point> {
	None
}
