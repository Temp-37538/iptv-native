//! A part of the catalogue: the page of its categories, and the page of one
//! category with its titles.
use super::{
    cards::{bring_in_sight, grid, kind_icon, kind_name, tile_rows, waiting_grid},
    parts::*,
};
use crate::{
    app::{App, Load, Peek, Route, Shelf},
    glide::smooth,
    motion::{Ease, QUICK, watch_pointer, while_on},
    ui::{rgb, *},
    with,
};
use iptv_core::{Category, Item, Kind};
use std::{cell::Cell, rc::Rc, time::Duration};
use zgx::{compose::prelude::*, reactive::Signal, theme::mix};

const LINE: f32 = 44.;
const COLUMN_GAP: f32 = 40.;
const MATCHES: u64 = 60;

/// Every category, in columns.
pub fn screen(app: &App, kind: Kind, cx: &mut Context) -> View {
    let shelf = app.shelf(kind);
    let answer = app.watch(
        cx,
        with!([app] move || {
            app.version.get();
            let source = app.source.get();
            move |engine: &iptv_core::Engine| {
                let Some(id) = source else { return Ok(Categories::default()) };
                Ok(Categories { shown: engine.categories(id, kind)?, hidden: engine.hidden_categories(id, kind)? })
            }
        }),
    );
    // Kept while the answer to a change comes: the page does not blink.
    let categories = cx.state(None::<Rc<Categories>>);
    let failed = cx.state(None::<String>);
    let effect = app.runtime.effect(with!([categories, failed] move || match answer.get() {
        Load::Wait => {}
        Load::Ready(answer) => {
            failed.set(None);
            categories.set(Some(answer));
        }
        Load::Failed(error) => {
            failed.set(Some(error));
        }
    }));
    cx.retain(effect);

    let hidden_open = cx.state(false);
    let lines = cx.state(Vec::<Line>::new());
    let matching = cx.state(0_u64);
    let effect = app.runtime.effect(with!([app, shelf, categories, hidden_open, lines, matching] move || {
        let wanted = shelf.filter.with(|text| text.trim().to_lowercase());
        let (columns, open) = (columns(app.viewport.get().0), hidden_open.get());
        let Some(all) = categories.get() else { return };
        let found: Vec<&Category> =
            all.shown.iter().filter(|category| category.name.to_lowercase().contains(&wanted)).collect();
        matching.set(found.len() as u64);
        lines.set(lay_out(&found, &all.hidden, columns, open));
    }));
    cx.retain(effect);

    let about = with!([app, matching] move || {
        let id = app.source.get();
        let name = app.sources.with(|all| all.iter().find(|s| Some(s.id) == id).map(|s| s.name.clone()));
        let count = counted(matching.get(), "category", "categories");
        name.map_or(count.clone(), |name| format!("{name} · {count}"))
    });
    let search = shelf.filter.clone();
    let tools = switch(
        with!([app] move || app.viewport.get().0 >= 1280.),
        with!([app] move |wide, _| {
            let field = page_search("Search a category", search.clone(), 32.);
            match wide {
                true => row().gap(20.).items_center().child(adult_lock(&app)).child(field.w(280.)),
                false => column().w_full().max_w(448.).gap(12.).items_stretch().child(field).child(adult_lock(&app)),
            }
        }),
    );
    let header = with!([app] move || {
        let wide = app.viewport.get().0 >= 1280.;
        if wide { Styles::new().flex_row().items_end().justify_between() } else { Styles::new().flex_col() }
    });
    let body = switch(
        with!([shelf, categories, failed, lines] move || {
            let none = categories.with(|all| all.as_ref().map(|all| all.shown.is_empty() && all.hidden.is_empty()));
            (none, failed.get(), lines.with(Vec::is_empty), shelf.filter.with(|text| text.trim().to_owned()))
        }),
        with!([app, shelf, lines, hidden_open] move |(none, failed, no_line, wanted), _| match (none, failed) {
            (None, None) => waiting(),
            (None, Some(error)) => empty(Icon::Alert, "Something went wrong", &error),
            (Some(true), _) => nothing(&app, kind),
            (Some(false), _) if no_line => {
                empty(kind_icon(kind), "No matching categories", &format!("No category name contains \"{wanted}\"."))
            }
            (Some(false), _) => {
                index(&app, kind, lines.clone(), shelf.categories_offset.clone(), hidden_open.clone())
            }
        }),
    );
    column()
        .w_full()
        .h_full()
        .pt(24.)
        .gap(16.)
        .items_stretch()
        .child(
            div()
                .w_full()
                .px(40.)
                .gap(16.)
                .reactive_style(header)
                .child(page_header(kind_name(kind), text_signal(about)).flex_grow(1.).flex_basis(0.).min_w(0.))
                .child(tools.shrink_0()),
        )
        .child(filling(body))
}

/// Takes the height left under a header.
pub fn filling(body: View) -> View {
    body.flex_col().items_stretch().w_full().flex_grow(1.).flex_basis(0.)
}

#[derive(Default, PartialEq)]
struct Categories {
    shown: Vec<Category>,
    hidden: Vec<Category>,
}

/// A category as a key: a new count or a new name makes a new line.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Named {
    id: String,
    name: String,
    pinned: bool,
    count: u64,
}

impl From<&Category> for Named {
    fn from(category: &Category) -> Self {
        Self { id: category.id.clone(), name: category.name.clone(), pinned: category.pinned, count: category.count }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Line {
    /// One category for each column, fewer at the end.
    Shown(Vec<Named>),
    HiddenTitle(usize),
    Hidden(Named),
}

fn columns(window: f32) -> usize {
    match window {
        2200.0.. => 5,
        1536.0.. => 4,
        1024.0.. => 3,
        _ => 2,
    }
}

/// The categories read down each column, then those hidden.
fn lay_out(shown: &[&Category], hidden: &[Category], columns: usize, open: bool) -> Vec<Line> {
    // No column is left empty: the first ones take one more.
    let (rows, more) = (shown.len() / columns, shown.len() % columns);
    let start = |column: usize| column * rows + column.min(more);
    let mut lines: Vec<Line> = (0..shown.len().div_ceil(columns))
        .map(|at| {
            let line = (0..columns).filter(|column| start(*column) + at < start(column + 1));
            Line::Shown(line.map(|column| shown[start(column) + at].into()).collect())
        })
        .collect();
    if !hidden.is_empty() {
        lines.push(Line::HiddenTitle(hidden.len()));
        if open {
            lines.extend(hidden.iter().map(|category| Line::Hidden(category.into())));
        }
    }
    lines
}

fn index(app: &App, kind: Kind, lines: Signal<Vec<Line>>, offset: Signal<f32>, open: Signal<bool>) -> View {
    let app = app.clone();
    let list = virtual_list(
        offset.clone(),
        LINE,
        6,
        with!([lines] move || lines.with(Vec::len)),
        move |at| lines.with(|lines| lines[at].clone()),
        move |_, line, _| {
            match line {
                Line::Shown(categories) => shown_line(&app, kind, categories),
                Line::HiddenTitle(count) => hidden_title(count, &open),
                Line::Hidden(category) => hidden_line(&app, kind, category),
            }
            .px(40.)
        },
    )
    .scrollbar_style(edge_bar())
    .w_full()
    .flex_grow(1.)
    .flex_basis(0.);
    smooth(offset, list)
}

fn shown_line(app: &App, kind: Kind, categories: Vec<Named>) -> View {
    // The window decides the columns before the lines follow.
    let missing = columns(app.viewport.get_untracked().0).saturating_sub(categories.len());
    let cells = categories.into_iter().map(|category| cell(app, kind, category));
    row()
        .w_full()
        .h(LINE)
        .gap(COLUMN_GAP)
        .children(cells.collect::<Vec<_>>())
        .children((0..missing).map(|_| div().flex_grow(1.).flex_basis(0.)).collect::<Vec<_>>())
}

/// Pins or hides a category, or brings it back.
fn change(app: &App, kind: Kind, id: &str, change: Change) {
    let Some(source) = app.source.get_untracked() else { return };
    let id = id.to_owned();
    app.act(
        move |engine| match change {
            Change::Pin(on) => engine.pin_category(source, kind, &id, on),
            Change::Hide(on) => engine.hide_category(source, kind, &id, on),
        },
        // A hidden category's titles leave the catalogue, a pinned one only moves.
        move |app, ()| if matches!(change, Change::Pin(_)) { app.changed() } else { app.reload() },
    );
}

#[derive(Clone, Copy)]
enum Change {
    Pin(bool),
    Hide(bool),
}

/// A name and its count, which gives way to the buttons under the pointer.
fn cell(app: &App, kind: Kind, category: Named) -> View {
    let app = app.clone();
    component(move |cx| {
        let over = cx.state(false);
        let lit = while_on(cx, QUICK, Ease::Out, &over);
        let Named { id, name, pinned, count } = category;
        let pin = with!([app, id] move || change(&app, kind, &id, Change::Pin(!pinned)));
        let hide = with!([app, id, name] move || {
            change(&app, kind, &id, Change::Hide(true));
            let undo = with!([app, id] move || change(&app, kind, &id, Change::Hide(false)));
            app.tell_undoable(format!("{name} hidden"), undo);
        });
        let end = switch(with!([over] move || over.get()), move |over, _| match over {
            true => row()
                .gap(2.)
                .child(ghost_icon(Icon::Pin, 28., if pinned { "Unpin" } else { "Pin" }).on_click(pin.clone()))
                .child(ghost_icon(Icon::EyeOff, 28., "Hide").on_click(hide.clone())),
            false => muted(thousands(count), 12.),
        });
        let open = with!([app, name] move || {
            app.go(Route::Category { kind, id: id.clone(), name: name.clone() });
        });
        row()
            .flex_grow(1.)
            .flex_basis(0.)
            .min_w(0.)
            .h(LINE)
            .gap(12.)
            .items_center()
            .border_edges(zgx::scene::Insets { bottom: 1., ..Default::default() })
            .border_color(fade(BORDER, 0.4))
            .cursor(Cursor::Pointer)
            .role(zgx::semantics::Role::Button)
            .accessible_label(name.clone())
            .reactive_style(move || Styles::new().text_color(mix(rgb(TEXT), rgb(PRIMARY), lit.get())))
            .when(pinned, |view| view.child(icon_filled(Icon::Pin, 12., MUTED)))
            .child(text(name).text_size(15.).truncate().flex_grow(1.).flex_basis(0.).min_w(0.))
            .child(end.shrink_0())
            .on_event(watch_pointer(over))
            .on_click(open)
    })
}

fn hidden_title(count: usize, open: &Signal<bool>) -> View {
    let label = format!("Hidden ({count})");
    plain(label.clone())
        .w_full()
        .h(LINE)
        .items_center()
        .justify_between()
        .child(text(label).text_size(14.).font_weight(500))
        .child(switch(with!([open] move || open.get()), |open, _| {
            icon(if open { Icon::ChevronDown } else { Icon::ChevronRight }, 16., MUTED)
        }))
        .on_click(with!([open] move || { open.update(|open| *open = !*open); }))
}

fn hidden_line(app: &App, kind: Kind, category: Named) -> View {
    let show = with!([app] move || change(&app, kind, &category.id, Change::Hide(false)));
    row()
        .w_full()
        .h(LINE)
        .gap(12.)
        .items_center()
        .child(muted(category.name, 14.).truncate().flex_grow(1.).flex_basis(0.).min_w(0.))
        .child(ghost("Show").on_click(show))
}

fn adult_lock(app: &App) -> View {
    const LABEL: &str = "Lock adult categories";
    let on = with!([app] move || app.settings.with(|settings| settings.adult_lock));
    plain(LABEL)
        .role(zgx::semantics::Role::CheckBox)
        .gap(8.)
        .items_center()
        .justify_start()
        .child(tick_box(on))
        .child(muted(LABEL, 14.))
        .on_click(with!([app] move || app.toggle_adult_lock()))
}

fn nothing(app: &App, kind: Kind) -> View {
    if app.syncing.with_untracked(Option::is_some) {
        return empty(kind_icon(kind), "The catalog is on its way", "It is downloading, this takes a few seconds.");
    }
    let source = app.source.get_untracked();
    if app.sources.with_untracked(|all| all.iter().any(|s| Some(s.id) == source && s.synced_at.is_none())) {
        return empty(kind_icon(kind), "No catalog yet", "Refresh this playlist to download it.");
    }
    empty(kind_icon(kind), "Nothing here", "Your provider has nothing in this part of the catalog.")
}

/// The titles of one category.
pub fn category(app: &App, kind: Kind, id: String, name: String, cx: &mut Context) -> View {
    let shelf = app.shelf(kind);
    app.choose_category(&shelf, &id);
    app.more(&shelf);
    let count = app.watch(
        cx,
        with!([app, id] move || {
            app.version.get();
            let (source, id) = (app.source.get(), id.clone());
            move |engine: &iptv_core::Engine| {
                let Some(source) = source else { return Ok(None) };
                let all = engine.categories(source, kind)?;
                Ok(all.into_iter().find(|category| category.id == id).map(|category| category.count))
            }
        }),
    );
    let about = move || match count.get() {
        Load::Ready(count) if count.is_some() => {
            let (one, many) = if kind == Kind::Live { ("channel", "channels") } else { ("title", "titles") };
            format!("{} · {}", kind_name(kind), counted(count.unwrap_or_default(), one, many))
        }
        _ => kind_name(kind).to_owned(),
    };

    // The channel watched is found again, however far it is in the list.
    cx.retain(app.runtime.effect(with!([app, shelf] move || {
        let Some((category, wanted)) = shelf.reveal.borrow().clone() else { return };
        if Some(category) != shelf.category.get() {
            return;
        }
        let at = shelf.items.with(|items| items.iter().position(|item| item.id == wanted));
        app.runtime.untracked(|| match at {
            Some(at) => bring_in_sight(&app, kind, at, &shelf.offset),
            None => app.more(&shelf),
        });
        if at.is_some() || app.is_whole(&shelf) {
            shelf.reveal.take();
        }
    })));

    // Kept with the category: back from a title finds the same results.
    let query = shelf.search.clone();
    let wanted = settled(app, &query, cx);
    let first = Cell::new(true);
    cx.retain(app.runtime.effect(with!([shelf] move || {
        shelf.search.with(|_| ());
        if !first.replace(false) {
            shelf.search_offset.set(0.);
        }
    })));
    let found = app.watch(
        cx,
        with!([app, wanted, id] move || {
            app.version.get();
            let (source, wanted, id) = (app.source.get(), wanted.get(), id.clone());
            move |engine: &iptv_core::Engine| match source {
                Some(source) if is_search(&wanted) => engine.search_category(source, kind, &id, &wanted, MATCHES),
                _ => Ok(Vec::new()),
            }
        }),
    );
    let body = switch(
        with!([wanted] move || wanted.with(|wanted| is_search(wanted))),
        with!([app, shelf] move |searching, _| match searching {
            true => matches(&app, kind, found.clone(), shelf.search_offset.clone()),
            false => filling(titles(&app, &shelf)),
        }),
    );
    let placeholder = match kind {
        Kind::Live => "Search channels in this category",
        Kind::Movie => "Search movies in this category",
        Kind::Series => "Search series in this category",
    };
    column()
        .w_full()
        .h_full()
        .pt(24.)
        .gap(24.)
        .items_stretch()
        .child(page_header(name, text_signal(about)).px(40.))
        .child(row().w_full().px(40.).child(page_search(placeholder, query, 40.).flex_grow(1.).max_w(448.)))
        .child(filling(body))
}

/// The site searches from two letters on.
fn is_search(text: &str) -> bool {
    text.trim().chars().count() >= 2
}

/// What `query` holds once the typing pauses.
fn settled(app: &App, query: &Signal<String>, cx: &mut Context) -> Signal<String> {
    let settled = cx.state(query.get_untracked());
    let tasks = cx.tasks();
    let effect = app.runtime.effect(with!([query, settled] move || {
        let typed = query.get();
        let (query, settled) = (query.clone(), settled.clone());
        tasks.spawn(async move {
            zgx::timer::sleep(Duration::from_millis(140)).await;
            if query.with_untracked(|now| *now == typed) {
                settled.set(typed);
            }
        });
    }));
    cx.retain(effect);
    settled
}

fn matches(app: &App, kind: Kind, found: Signal<Load<Vec<Item>>>, offset: Signal<f32>) -> View {
    let ready = with!([found] move || !found.with(Load::waits));
    let results = loaded(
        found,
        with!([app] move |found: Rc<Vec<Item>>, _| {
            if found.is_empty() {
                return empty(Icon::Search, "No results", "Try another term in this category.");
            }
            tile_rows(&app, kind, found.iter().cloned().map(Rc::new).collect())
        }),
    );
    let results = held(app, ready, &offset, results);
    let page = scroll(offset.clone()).scrollbar_style(edge_bar()).w_full().flex_grow(1.).flex_basis(0.);
    smooth(offset, page.child(results.px(40.)))
}

fn titles(app: &App, shelf: &Shelf) -> View {
    switch(
        with!([shelf] move || (shelf.loaded.get(), shelf.error.get(), shelf.items.with(Vec::is_empty))),
        with!([app, shelf] move |(loaded, error, none), _| match (loaded, error, none) {
            (false, ..) => waiting_grid(&app, shelf.kind),
            (true, Some(error), true) => empty(Icon::Alert, "Something went wrong", &error),
            (true, None, true) => empty(kind_icon(shelf.kind), "Nothing in this category", "Try another category."),
            _ => {
                let more = with!([app, shelf] move || app.more(&shelf));
                grid(&app, shelf.kind, shelf.items.clone(), shelf.offset.clone(), more)
            }
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Category {
        Category { id: name.into(), name: name.into(), pinned: false, count: 1 }
    }

    #[test]
    fn categories_read_down_the_columns() {
        let all = ["a", "b", "c", "d", "e"].map(named);
        let shown: Vec<&Category> = all.iter().collect();
        let names = |line: &Line| match line {
            Line::Shown(all) => all.iter().map(|category| category.name.as_str()).collect::<String>(),
            Line::HiddenTitle(count) => format!("({count})"),
            Line::Hidden(category) => format!("-{}", category.name),
        };
        let read =
            |hidden: &[Category], open| -> Vec<String> { lay_out(&shown, hidden, 3, open).iter().map(names).collect() };
        assert_eq!(read(&[], false), ["ace", "bd"]);
        assert_eq!(read(&[named("x")], false), ["ace", "bd", "(1)"]);
        assert_eq!(read(&[named("x")], true), ["ace", "bd", "(1)", "-x"]);
        assert!(lay_out(&[], &[], 3, true).is_empty());
        let all = ["a", "b", "c", "d", "e", "f", "g", "h", "i"].map(named);
        let shown: Vec<&Category> = all.iter().collect();
        let read: Vec<String> = lay_out(&shown, &[], 4, false).iter().map(names).collect();
        assert_eq!(read, ["adfh", "begi", "c"]);
    }
}
