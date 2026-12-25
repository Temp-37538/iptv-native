//! One field for the whole catalogue.
use super::{
    browse::filling,
    cards::{content_width, kind_icon, kind_name, open},
    parts::{columns_row, in_columns, page_header, see_all},
};
use crate::{
    app::{App, Peek},
    glide::smooth,
    media::picture,
    ui::{rgb, *},
    with,
};
use iptv_core::{Item, Kind};
use std::{rc::Rc, time::Duration};
use zgx::{compose::prelude::*, reactive::Signal};

/// How many of each kind show while all are searched.
const FIRST: usize = 60;
const LINE: f32 = 72.;
const KINDS: [Kind; 3] = [Kind::Live, Kind::Movie, Kind::Series];

/// What was found, and among which kind: the answer to an earlier choice
/// stays in sight until the next one comes.
struct Found {
    only: Option<Kind>,
    items: Vec<(Kind, Vec<Item>)>,
}

fn columns(width: f32) -> usize {
    match width {
        2200.0.. => 4,
        1240.0.. => 3,
        720.0.. => 2,
        _ => 1,
    }
}

pub fn screen(app: &App, cx: &mut Context) -> View {
    // Searched once the typing pauses.
    let settled = cx.state(app.query.get_untracked());
    let tasks = cx.tasks();
    let first = std::cell::Cell::new(true);
    let effect = app.runtime.effect(with!([app, settled] move || {
        let typed = app.query.get();
        if !first.replace(false) {
            app.search_offset.set(0.);
        }
        let (query, settled) = (app.query.clone(), settled.clone());
        tasks.spawn(async move {
            zgx::timer::sleep(Duration::from_millis(140)).await;
            if query.with_untracked(|now| *now == typed) {
                settled.set(typed);
            }
        });
    }));
    cx.retain(effect);

    let found = app.watch(
        cx,
        with!([app, settled] move || {
            app.version.get();
            let (source, wanted, only) = (app.source.get(), settled.get(), app.query_kind.get());
            move |engine: &iptv_core::Engine| {
                // One more than shown tells whether there are others.
                let limit = if only.is_some() { i64::MAX as u64 } else { FIRST as u64 + 1 };
                let mut items = Vec::new();
                if let Some(source) = source {
                    for kind in KINDS.into_iter().filter(|kind| only.is_none_or(|only| only == *kind)) {
                        items.push((kind, engine.search(source, &wanted, &[kind], limit)?));
                    }
                }
                Ok(Found { only, items })
            }
        }),
    );
    let about = with!([app] move || {
        let id = app.source.get();
        let name = app.sources.with(|all| all.iter().find(|s| Some(s.id) == id).map(|s| s.name.clone()));
        name.map_or_else(String::new, |name| format!("Search channels, movies, and series from {name}."))
    });
    let only = |kind: Option<Kind>, symbol: Option<Icon>, label: &'static str| {
        choice(symbol, label, with!([app] move || app.query_kind.get() == kind))
            .on_click(with!([app] move || choose(&app, kind)))
    };
    let results =
        loaded(found, with!([app] move |found: Rc<Found>, _| results(&app, &found, &settled.get_untracked())));
    column()
        .w_full()
        .h_full()
        .items_stretch()
        .child(
            column()
                .px(40.)
                .pt(24.)
                .pb(24.)
                .gap(24.)
                .items_stretch()
                .child(page_header("Search", text_signal(about)))
                .child(field_with_focus(app, cx))
                .child(
                    row()
                        .gap(8.)
                        .child(only(None, None, "All"))
                        .child(only(Some(Kind::Live), Some(Icon::Tv), "Channels"))
                        .child(only(Some(Kind::Movie), Some(Icon::Film), "Movies"))
                        .child(only(Some(Kind::Series), Some(Icon::Movies), "Series")),
                ),
        )
        .child(filling(results))
}

/// Searches one kind, or all of them, from the top.
fn choose(app: &App, kind: Option<Kind>) {
    if app.query_kind.set(kind) {
        app.search_offset.set(0.);
    }
}

fn field_with_focus(app: &App, cx: &mut Context) -> View {
    row()
        .w_full()
        .max_w(768.)
        .h(48.)
        .px(12.)
        .gap(12.)
        .items_center()
        .rounded(8.)
        .bg(rgb(BACKGROUND))
        .border_1()
        .border_color(rgb(BORDER))
        .child(icon(Icon::Search, 16., MUTED))
        .child(
            text_input("Search", app.query.clone())
                .placeholder("Search the entire playlist...")
                .placeholder_color(fade(MUTED, 0.7))
                .apply(bare_field)
                .text_size(16.)
                .apply(|field| focused(field, cx)),
        )
}

fn results(app: &App, found: &Found, wanted: &str) -> View {
    let nothing = |title, hint| page(app.search_offset.clone(), empty(Icon::Search, title, hint));
    if wanted.trim().is_empty() {
        return filling(nothing("Start typing to search", "Part of a title is enough, with or without accents."));
    }
    let mut parts = found.items.iter().filter(|(_, items)| !items.is_empty()).peekable();
    if parts.peek().is_none() {
        return filling(nothing("No results", "Try another search term or content type."));
    }
    if found.only.is_some()
        && let Some((kind, items)) = parts.next()
    {
        return whole(app, *kind, items);
    }
    let parts = parts.map(|(kind, items)| first(app, *kind, items)).collect::<Vec<_>>();
    filling(page(app.search_offset.clone(), column().w_full().gap(32.).items_stretch().children(parts)))
}

fn part_title(kind: Kind, count: String) -> View {
    row()
        .gap(8.)
        .items_center()
        .child(text(kind_name(kind)).text_size(18.).font_weight(600).letter_spacing(-0.45).heading(2))
        .child(muted(format!("({count})"), 14.))
}

/// The best matches of a kind, and the way to the others.
fn first(app: &App, kind: Kind, items: &[Item]) -> View {
    let more = items.len() > FIRST;
    let items: Vec<Rc<Item>> = items.iter().take(FIRST).cloned().map(Rc::new).collect();
    let count = items.len();
    let title = part_title(kind, format!("{count}{}", if more { "+" } else { "" }));
    let lines = in_columns(
        with!([app] move || columns(content_width(&app))),
        count,
        with!([app] move |at| result(&app, &items[at])),
    );
    // At both ends: the last lines are far from the title.
    let named = format!("See all {}", kind_name(kind).to_lowercase());
    let all = |shown: &str| see_all(shown, named.clone()).on_click(with!([app] move || choose(&app, Some(kind))));
    let title = row().w_full().items_center().justify_between().child(title);
    column()
        .w_full()
        .gap(12.)
        .items_stretch()
        .child(title.when(more, |view| view.child(all("See all"))))
        .child(lines)
        .when(more, |view| view.child(row().child(all(&named))))
}

/// Every match of a kind, only the lines in sight being built.
fn whole(app: &App, kind: Kind, items: &[Item]) -> View {
    let items: Rc<Vec<Rc<Item>>> = Rc::new(items.iter().cloned().map(Rc::new).collect());
    let title = part_title(kind, thousands(items.len() as u64));
    let lines = switch(
        with!([app] move || columns(content_width(&app))),
        with!([app] move |columns, _| {
            let count = items.len().div_ceil(columns);
            let build = with!([app, items] move |_: Signal<usize>, line: usize, _: &mut Context| {
                let line = items.iter().skip(line * columns).take(columns).map(|item| result(&app, item));
                columns_row(columns, line.collect()).px(40.).h(LINE)
            });
            let lines = virtual_list(app.search_offset.clone(), LINE, 4, move || count, |line| line, build)
                .scrollbar_style(edge_bar())
                .w_full()
                .h_full();
            smooth(app.search_offset.clone(), lines)
        }),
    );
    filling(column()).gap(12.).child(title.px(40.)).child(filling(lines))
}

/// A title found: its image and its name.
fn result(app: &App, item: &Rc<Item>) -> View {
    let symbol = kind_icon(item.kind);
    let (fit, size) = match item.kind {
        Kind::Live => (ObjectFit::Contain, 48.),
        _ => (ObjectFit::Cover, 56.),
    };
    let thumbnail = row()
        .size(56., 56.)
        .shrink_0()
        .rounded(8.)
        .overflow_hidden()
        .items_center()
        .justify_center()
        .bg(rgb(RAISED))
        .child(picture(app, item.image.as_deref(), fit, (size, size), 0., move || {
            row().items_center().justify_center().child(icon(symbol, 24., FAINT))
        }));
    plain(item.name.clone())
        .w_full()
        .py(8.)
        .gap(16.)
        .items_center()
        .justify_start()
        .hover(|s| s.text_color(rgb(PRIMARY)))
        .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
        .child(thumbnail)
        .child(
            text(item.name.clone()).text_size(14.).font_weight(500).truncate().flex_grow(1.).flex_basis(0.).min_w(0.),
        )
        .on_click(with!([app, item] move || open(&app, &item)))
}
