//! The side list's own New tab buttons, each with the tab bar's block strip
//! ([`super::addstrip`]): one under a session's last tab, and one that shows
//! between two tabs.
//!
//! The first ([`Place::List`]) stands under the current session's tabs. A
//! press on another session's tab leaves it where it is until the pointer
//! leaves the list, so nothing moves under a second click; until then it
//! opens its tabs in the session it stands in.
//!
//! The second ([`Place::Gap`]) waits for a mouse to rest on the line between
//! two tabs of a session: the tabs below move down a little and a + shows in
//! the gap. It works as any New tab button: rested on, held or right-clicked,
//! the gap grows to hold the strip, and what is chosen opens as a tab right
//! there. It folds once the pointer leaves it. Tabs that are sorted or
//! grouped some other way, or filtered, have no such gaps: a new tab would
//! not stay where it was put.
//!
//! Both live in the session's group, beside its rows: the rows below the gap
//! move by the first one's margin (`--gap`), and the button's box, which has
//! no place in the rows' flow, grows by the same height over the same time
//! (`styles/tabs.css`, `.tn-vt-add`).

use stencil_icons::IconHandle;
use stencil_ui::{Event, EventKind, NodeId, PointerButton, PointerType, Tag, TimerId, gfx::Vec2};

use super::{
	Tern,
	addstrip::{self, Place},
	commands::Command,
	menus, panedrag, tabbar, tabdrag, vtabs,
};
use crate::settings::{TabGrouping, TabSorting};

/// How far off the line between two tabs the pointer still rests on it, px.
const REACH: f32 = 4.0;
/// How long the pointer rests on the line before the gap opens.
const REST_MS: f64 = 300.0;
/// How long the pointer may be off the gap before it folds.
const LEAVE_MS: f64 = 250.0;
/// How long the gap takes to fold (tabs.css `.tn-vt-add`).
const FOLD_MS: f64 = 180.0;
/// How long a chosen block's tab may take to show in the gap's place.
const TAKE_MS: f64 = 400.0;
/// The gap's height with only its + in it.
const SLOT: f32 = 20.0;
/// A row's height (shell.css `.nav-row`), which the + under them has too.
const ROW: f32 = 30.0;
/// A cell of the strip, its rows' height, and the well's space around them.
const CELL: f32 = 28.0;
const MORE: f32 = 16.0;
const APART: f32 = 8.0;
const PAD: f32 = 2.0;

/// The buttons' boxes and where the gap is.
#[derive(Default)]
pub struct TabGap {
	list:   NodeId,
	gap:    NodeId,
	/// The session [`Place::List`] stands in.
	home:   Option<u64>,
	/// Where the pointer was last in the list, window px.
	at:     Vec2,
	/// The tab the pointer rests above, and the timer that opens the gap.
	rest:   Option<(u64, TimerId)>,
	/// The tab the gap is above, and its session.
	before: Option<(u64, u64)>,
	/// A tab is about to take the gap's place.
	taken:  bool,
	/// The pointer is off the gap.
	off:    bool,
	/// The pointer is in the list.
	over:   bool,
}

/// Mounts both under the list, out of sight until [`home`] and [`reveal`].
pub fn mount(app: &mut Tern) {
	let list = vtabs::list(app);
	for at in [Place::List, Place::Gap] {
		let ui = &mut app.ui;
		let [root, button, strip] = [Tag::Div, Tag::Button, Tag::Div].map(|tag| ui.create(tag));
		ui.append(list, root);
		ui.append(root, button);
		ui.append(root, strip);
		ui.add_class(root, "tn-vt-add");
		ui.add_class(root, "away");
		ui.toggle_class(root, "between", at == Place::Gap);
		ui.attach_component_sheets(root, "tn-vt-add", &[tabbar::TABS]);
		ui.add_class(button, "tn-vt-new");
		ui.set_attr(button, "aria-label", stencil_i18n::tr!("core.vtabs.new_tab"));
		ui.set_attr(button, "title", Command::NewTab.title());
		ui.on_event(button, EventKind::Click, move |doc, _| {
			super::defer(doc, move |app| addstrip::click(app, at));
		});
		ui.add_class(strip, "vt-blocks");
		let icon = IconHandle::mount(Command::NewTab.icon(), ui, button);
		let add = addstrip::mount(ui, at, button, icon, strip);
		if at == Place::List {
			panedrag::attach_space(ui, button, None);
			super::files::drag::attach_new_tab(ui, button);
		}
		app.tabbar.add[at] = add;
		match at {
			Place::List => app.vtabs.gap.list = root,
			_ => app.vtabs.gap.gap = root,
		}
	}
	app.ui.on_event(list, EventKind::PointerMove, |doc, ev| {
		if ev.pointer.kind == PointerType::Mouse {
			let at = Vec2::new(ev.x, ev.y);
			super::defer_tracked(doc, move |app| moved(app, at));
		}
	});
	app.ui
		.on_event(list, EventKind::PointerDown, |doc, ev: &mut Event| {
			if ev.button == PointerButton::Primary {
				super::defer_tracked(doc, forget);
			}
		});
	app.ui.on_event(list, EventKind::PointerLeave, |doc, _| {
		super::defer_tracked(doc, |app| {
			app.vtabs.gap.over = false;
			forget(app);
			off(app);
			if app
				.vtabs
				.gap
				.home
				.is_some_and(|home| home != app.session.space)
			{
				app.render();
			}
		});
	});
}

/// Whether tabs show where they are kept, so one can open between two.
fn placed(app: &Tern) -> bool {
	let settings = &app.session.settings;
	by_session(app) && settings.tab_sorting == TabSorting::Manual
}

/// Whether the list shows every tab of each session.
fn by_session(app: &Tern) -> bool {
	app.session.settings.tab_grouping == TabGrouping::Session && !vtabs::filtered(app)
}

/// The session the + at `at` opens tabs in.
pub fn space(app: &Tern, at: Place) -> Option<u64> {
	match at {
		Place::Bar => None,
		Place::List => app.vtabs.gap.home,
		Place::Gap => app.vtabs.gap.before.map(|(_, space)| space),
	}
}

/// The tab the gap is above.
pub fn before(app: &Tern) -> Option<u64> {
	app.vtabs.gap.before.map(|(tab, _)| tab)
}

/// The + under a session's tabs, and that session, while it shows.
pub fn shown(app: &Tern) -> Option<(u64, NodeId)> {
	app.vtabs.gap.home.map(|home| (home, app.vtabs.gap.list))
}

/// The session the + belongs under now: the current one, but where it is
/// while the pointer is in the list.
pub fn wants(app: &Tern) -> Option<u64> {
	let gap = &app.vtabs.gap;
	if !by_session(app) {
		return None;
	}
	gap.home
		.filter(|&home| gap.over && app.session.spaces.iter().any(|sp| sp.id == home))
		.or(Some(app.session.space))
}

/// Whether [`home`] would move the + under a session's tabs.
pub fn moves(app: &Tern) -> bool {
	app.vtabs.gap.home != wants(app)
}

/// Before the list's groups change: both boxes leave them, as a group takes
/// what is in it along, and the gap's place is free for the tab that takes
/// it.
///
/// The rows below come up to a tab smaller than the open gap from under their
/// group's end, which shows them while they move (tabs.css `.filling`).
pub fn park(app: &mut Tern) {
	let taken = app.vtabs.gap.taken;
	drop_gap(app);
	let (list, add) = (vtabs::list(app), app.vtabs.gap.list);
	app.ui.append(list, add);
	if taken {
		app.ui.add_class(list, "filling");
		app.ui
			.debounce(add, vtabs::SETTLE_MS, move |doc| doc.remove_class(list, "filling"));
	}
}

/// After the list's groups changed: the + under a session's tabs goes there.
pub fn home(app: &mut Tern) {
	let home = wants(app).and_then(|space| Some((space, vtabs::group(app, space)?.root)));
	let add = app.vtabs.gap.list;
	if home.is_none() {
		addstrip::close(app, Place::List);
	}
	let (space, root) = home.unzip();
	app.vtabs.gap.home = space;
	app.ui.toggle_class(add, "away", root.is_none());
	if let Some(root) = root
		&& app.ui.parent(add) != Some(root)
	{
		app.ui.append(root, add);
	}
}

/// The line between two tabs at `at` (window px): the tab under it and its
/// session.
fn line(app: &Tern, at: Vec2) -> Option<(u64, u64)> {
	let (space, _) = vtabs::group_at(app, at)?;
	let rows = vtabs::rows_of(app, space);
	rows.windows(2).find_map(|pair| {
		let (above, below) = (app.ui.rect_now(pair[0].1).raw(), app.ui.rect_now(pair[1].1).raw());
		let line = f32::midpoint(above.y + above.h, below.y);
		((at.y - line).abs() <= REACH).then_some((pair[1].0, space))
	})
}

/// The mouse moved in the list.
fn moved(app: &mut Tern, at: Vec2) {
	app.vtabs.gap.over = true;
	app.vtabs.gap.at = at;
	if app.vtabs.gap.before.is_some() {
		let slot = app.ui.rect_now(app.vtabs.gap.gap).raw();
		if at.y >= slot.y - REACH && at.y <= slot.y + slot.h.max(SLOT) + REACH {
			back(app);
		} else {
			off(app);
		}
		return;
	}
	let free =
		placed(app) && !tabdrag::pressed(app) && !menus::is_open(app) && !addstrip::is_open(app);
	let next = line(app, at).filter(|_| free);
	if next.map(|(tab, _)| tab) == app.vtabs.gap.rest.map(|(tab, _)| tab) {
		return;
	}
	forget(app);
	let Some((tab, space)) = next else {
		return;
	};
	let gap = app.vtabs.gap.gap;
	let timer = app.ui.after_for(gap, REST_MS, move |doc| {
		super::defer_tracked(doc, move |app| {
			app.vtabs.gap.rest = None;
			// The list may have scrolled under a pointer that stayed.
			if line(app, app.vtabs.gap.at) == Some((tab, space)) {
				reveal(app, tab, space);
			}
		});
	});
	app.vtabs.gap.rest = Some((tab, timer));
}

/// The pointer rests on no line.
fn forget(app: &mut Tern) {
	if let Some((_, timer)) = app.vtabs.gap.rest.take() {
		let gap = app.vtabs.gap.gap;
		app.ui.cancel_timer_for(gap, timer);
	}
}

/// Opens the gap above `tab` of session `space`.
fn reveal(app: &mut Tern, tab: u64, space: u64) {
	drop_gap(app);
	if !placed(app) || tabdrag::pressed(app) || menus::is_open(app) {
		return;
	}
	let (Some(group), Some(row)) = (vtabs::group(app, space), vtabs::row(app, tab)) else {
		return;
	};
	let gap = app.vtabs.gap.gap;
	let zoom = app.ui.zoom_of(group.root);
	let top = app.ui.rect_now(row).raw().y - app.ui.rect_now(group.root).raw().y;
	app.ui.append(group.root, gap);
	app.ui.style(gap).var("--top", &px(zoom.local(top)));
	app.ui.remove_class(gap, "away");
	app.ui.add_class(row, "gap-at");
	app.vtabs.gap.before = Some((tab, space));
	app.vtabs.gap.off = false;
	size(app, Place::Gap, SLOT);
	addstrip::enter(app, Place::Gap);
}

/// The pointer left the gap: it folds unless the pointer comes back or its
/// strip is out, which folds it itself.
fn off(app: &mut Tern) {
	if app.vtabs.gap.before.is_none() || app.vtabs.gap.off {
		return;
	}
	app.vtabs.gap.off = true;
	// The gap opened under a pointer that may not have moved since, and told
	// the strip so itself ([`reveal`]).
	addstrip::exit(app, Place::Gap);
	let gap = app.vtabs.gap.gap;
	app.ui.debounce(gap, LEAVE_MS, |doc| {
		super::defer_tracked(doc, |app| {
			if app.vtabs.gap.off && !addstrip::open_at(app, Place::Gap) {
				hide(app);
			}
		});
	});
}

/// The pointer came back to the gap, which may be folding already.
fn back(app: &mut Tern) {
	if !std::mem::take(&mut app.vtabs.gap.off) {
		return;
	}
	if !addstrip::open_at(app, Place::Gap) {
		size(app, Place::Gap, SLOT);
	}
	addstrip::enter(app, Place::Gap);
}

/// Folds the gap away.
fn hide(app: &mut Tern) {
	let Some((tab, _)) = app.vtabs.gap.before else {
		return;
	};
	size(app, Place::Gap, 0.0);
	let gap = app.vtabs.gap.gap;
	app.ui.debounce(gap, FOLD_MS, move |doc| {
		super::defer_tracked(doc, move |app| {
			if before(app) == Some(tab) && app.vtabs.gap.off {
				drop_gap(app);
			}
		});
	});
	app.vtabs.gap.off = true;
}

/// A tab is about to open in the gap: it stays until the list shows the tab
/// ([`park`]).
pub fn take(app: &mut Tern) {
	app.vtabs.gap.taken = true;
	let gap = app.vtabs.gap.gap;
	app.ui.debounce(gap, TAKE_MS, |doc| {
		super::defer_tracked(doc, |app| {
			// The tab showed meanwhile, and another gap may be open.
			if app.vtabs.gap.taken {
				drop_gap(app);
			}
		});
	});
}

/// Takes the gap away at once.
fn drop_gap(app: &mut Tern) {
	let (list, gap) = (vtabs::list(app), app.vtabs.gap.gap);
	let Some((tab, _)) = app.vtabs.gap.before.take() else {
		return;
	};
	app.vtabs.gap.taken = false;
	addstrip::close(app, Place::Gap);
	if let Some(row) = vtabs::row(app, tab) {
		app.ui.remove_class(row, "gap-at");
		app.ui.style(row).var("--gap", &px(0.0));
	}
	app.ui.add_class(gap, "away");
	app.ui.append(list, gap);
}

/// Gives the box at `at`, and the gap it stands in, the height `h`.
fn size(app: &mut Tern, at: Place, h: f32) {
	let root = match at {
		Place::Bar => return,
		Place::List => app.vtabs.gap.list,
		Place::Gap => app.vtabs.gap.gap,
	};
	app.ui.style(root).var("--h", &px(h));
	if at == Place::Gap
		&& let Some(row) = before(app).and_then(|tab| vtabs::row(app, tab))
	{
		app.ui.style(row).var("--gap", &px(h));
	}
}

fn px(v: f32) -> String {
	format!("{v}px")
}

/// The strip at `at` stretches out: its box grows to the rows its icons wrap
/// to in the list's width.
pub fn spread(app: &mut Tern, at: Place, strip: NodeId) {
	let Some(root) = app.ui.parent(strip) else {
		return;
	};
	let zoom = app.ui.zoom_of(root);
	let width = zoom.local(app.ui.rect_now(root).raw().w) - 2.0 * PAD;
	let (mut rows, mut x) = (1.0, CELL);
	for icon in addstrip::offered(&app.ui, strip) {
		let w = if app.ui.has_class(icon, "tb-more") {
			MORE
		} else if app.ui.has_class(icon, "tb-session") {
			CELL + APART
		} else {
			CELL
		};
		if x + w > width {
			(rows, x) = (rows + 1.0, 0.0);
		}
		x += w;
	}
	app.ui.add_class(root, "open");
	size(app, at, CELL.mul_add(rows, 2.0 * PAD));
}

/// The strip at `at` folded.
pub fn fold(app: &mut Tern, at: Place) {
	let gap = &app.vtabs.gap;
	let root = if at == Place::Gap { gap.gap } else { gap.list };
	app.ui.remove_class(root, "open");
	match at {
		Place::Gap if app.vtabs.gap.taken => {},
		Place::Gap => hide(app),
		_ => {
			app.ui.style(root).var("--h", &px(ROW));
		},
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::{
		session::Session,
		settings::{Settings, TabOrientation},
	};

	/// Three side tabs, and the middles of the two lines between them.
	fn side_tabs() -> (Tern, [Vec2; 2]) {
		let settings = Settings { tabs: TabOrientation::Vertical, ..Settings::default() };
		let mut app = Tern::new(Session::new(settings, std::env::temp_dir(), true));
		app.ui.set_viewport(1280.0, 800.0, 1.0);
		app.session.new_tab();
		app.session.new_tab();
		pass(&mut app, 1000.0);
		pass(&mut app, 2000.0);
		let rows = vtabs::rows_of(&app, app.session.space);
		let lines = [1, 2].map(|at: usize| {
			let row = app.ui.rect_now(rows[at].1).raw();
			Vec2::new(row.x + row.w / 2.0, row.y)
		});
		(app, lines)
	}

	fn pass(app: &mut Tern, now: f64) {
		app.ui.update(now);
		app.ui.run_callbacks();
		app.drain_deferred();
		app.render();
	}

	fn height(app: &Tern) -> f32 {
		app.ui.rect_now(app.vtabs.gap.gap).raw().h
	}

	#[test]
	fn a_pointer_back_while_the_gap_folds_opens_it_again() {
		let (mut app, [first, _]) = side_tabs();
		moved(&mut app, first);
		pass(&mut app, 2000.0 + REST_MS + 1.0);
		assert!(before(&app).is_some());
		pass(&mut app, 2700.0);
		moved(&mut app, Vec2::new(first.x, first.y + 200.0));
		pass(&mut app, 2700.0 + LEAVE_MS + 1.0);
		moved(&mut app, first);
		pass(&mut app, 3200.0);
		pass(&mut app, 3500.0);
		assert!(before(&app).is_some());
		assert!(height(&app) >= SLOT - 0.5, "the gap stayed folded: {}", height(&app));
	}

	#[test]
	fn a_gap_opened_after_a_tab_took_the_last_one_stays() {
		let (mut app, [first, second]) = side_tabs();
		moved(&mut app, first);
		pass(&mut app, 2000.0 + REST_MS + 1.0);
		take(&mut app);
		park(&mut app);
		home(&mut app);
		pass(&mut app, 2310.0);
		moved(&mut app, second);
		pass(&mut app, 2310.0 + REST_MS + 1.0);
		let open = before(&app);
		assert!(open.is_some());
		pass(&mut app, 2301.0 + TAKE_MS + 20.0);
		assert_eq!(before(&app), open);
	}

	#[test]
	fn a_list_scrolled_under_the_resting_pointer_opens_no_gap() {
		let (mut app, [first, _]) = side_tabs();
		moved(&mut app, first);
		// The line is no longer where the pointer rests.
		app.vtabs.gap.at.y += 15.0;
		pass(&mut app, 2000.0 + REST_MS + 1.0);
		assert_eq!(before(&app), None);
	}
}
