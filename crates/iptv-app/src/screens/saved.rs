//! The favourites and what to watch later, from every source.
use super::{
    cards::{content_width, kind_icon, open},
    parts::*,
};
use crate::{
    app::{App, List, Load, Spot},
    clock,
    media::picture,
    ui::{rgb, *},
    with,
};
use iptv_core::{Engine, Item, Kind, Listed};
use std::rc::Rc;
use zgx::compose::prelude::*;

/// The lists stay on one column in a window of a common size.
fn columns(width: f32) -> usize {
    match width {
        1700.0.. => 3,
        1100.0.. => 2,
        _ => 1,
    }
}

pub fn screen(app: &App, favorites: bool, cx: &mut Context) -> View {
    let list = if favorites { List::Favorites } else { List::WatchLater };
    let answer = app.watch(
        cx,
        with!([app] move || {
            app.version.get();
            move |engine: &Engine| list.read(engine)
        }),
    );
    let about = with!([answer] move || match answer.get() {
        Load::Ready(entries) => counted(entries.len() as u64, "item", "items"),
        _ => String::new(),
    });
    let nothing = switch_or_none(
        with!([answer] move || matches!(answer.get(), Load::Ready(entries) if entries.is_empty())),
        move |none, _| none.then(|| nothing(list)),
    );
    let ready = with!([answer] move || !answer.with(Load::waits));
    let lines = loaded(
        answer,
        with!([app] move |entries: Rc<Vec<Listed>>, _| {
            if entries.is_empty() {
                return row();
            }
            let count = entries.len();
            let cell = with!([app] move |at: usize| {
                column().w_full().items_stretch().child(line(&app, list, &entries[at])).child(divider())
            });
            let columns = with!([app] move || columns(content_width(&app)));
            in_columns(columns, count, cell)
        }),
    );
    let spot = if favorites { Spot::Favorites } else { Spot::WatchLater };
    let content = column().gap(24.).items_stretch().child(page_header(list.title(), text_signal(about))).child(lines);
    div()
        .relative()
        .flex_col()
        .w_full()
        .h_full()
        .items_stretch()
        .child(nothing.absolute().left(0.).top(0.).w_full().h_full())
        .child(page_to_come(app, ready, app.offset(spot), content))
}

/// Said in the middle of the whole page, its title aside.
fn nothing(list: List) -> View {
    let message = match list {
        List::Favorites => empty(Icon::Heart, "No favorites yet", "Add favorites from channel, movie or series pages"),
        List::WatchLater => empty(
            Icon::Clock,
            "No items in Watch Later",
            "Add items to watch later from channel, movie or series pages",
        ),
    };
    column().w_full().h_full().justify_center().child(message)
}

/// A poster for a film or a series, a square logo for a channel.
fn thumbnail(app: &App, item: &Item) -> View {
    let missing = {
        let symbol = kind_icon(item.kind);
        move || row().items_center().justify_center().child(icon(symbol, 16., FAINT))
    };
    let (height, fit, size) = match item.kind {
        Kind::Live => (40., ObjectFit::Contain, (28., 28.)),
        _ => (60., ObjectFit::Cover, (40., 60.)),
    };
    row()
        .size(40., height)
        .shrink_0()
        .rounded(4.)
        .overflow_hidden()
        .items_center()
        .justify_center()
        .bg(fade(RAISED, 0.6))
        .child(picture(app, item.image.as_deref(), fit, size, 0., missing))
}

pub fn line(app: &App, list: List, entry: &Listed) -> View {
    let item = Rc::new(entry.item.clone());
    let available = entry.available;
    let kind = match item.kind {
        Kind::Live => "Channel",
        Kind::Movie => "Movie",
        Kind::Series => "Series",
    };
    let added = clock::date(entry.saved_at).map(|day| format!("Added {day}"));
    // Only worth saying when there are several.
    let source = app.sources.with_untracked(|all| {
        let source = all.iter().find(|source| source.id == item.source_id);
        source.filter(|_| all.len() > 1).map(|source| source.name.clone())
    });
    let gone = (!available).then(|| "Removed by the provider".to_owned());
    let about = [Some(kind.to_owned()), added, source, gone].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let remove = with!([app, item] move || app.put_in_list(&item, list, false));
    row()
        .w_full()
        // As tall for a channel as for a poster: columns stay level.
        .h(84.)
        .gap(16.)
        .items_center()
        .child(
            row()
                .flex_grow(1.)
                .flex_basis(0.)
                .min_w(0.)
                .gap(16.)
                .items_center()
                .when(available, |view| {
                    view.cursor(Cursor::Pointer)
                        .role(zgx::semantics::Role::Button)
                        .accessible_label(item.name.clone())
                        .hover(|s| s.text_color(rgb(PRIMARY)))
                        .on_click(with!([app, item] move || open(&app, &item)))
                })
                .when(!available, |view| view.opacity(0.45))
                .child(thumbnail(app, &item))
                .child(
                    column()
                        .flex_grow(1.)
                        .flex_basis(0.)
                        .min_w(0.)
                        .gap(2.)
                        .items_stretch()
                        .child(text(item.name.clone()).text_size(15.).font_weight(500).truncate())
                        .child(muted(about, 12.).truncate()),
                ),
        )
        .child(ghost_icon(Icon::Trash, 32., "Remove").on_click(remove))
}
