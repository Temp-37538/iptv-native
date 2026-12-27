//! The way into one source: its parts, and what was kept from it.
use super::{cards::content_width, home::subscription, parts::*, saved};
use crate::{
    app::{App, List, Load, Route, Spot},
    motion::{Ease, QUICK, watch_pointer, while_on},
    ui::{rgb, *},
    with,
};
use iptv_core::{Kind, Listed};
use std::rc::Rc;
use zgx::{compose::prelude::*, reactive::Signal, theme::mix};

/// How much of each list is shown.
const PREVIEW: usize = 5;
/// From this window width on, the two lists are side by side.
const WIDE: f32 = 1024.;
/// The room the four parts need to stay on one line. Under it, two by two.
const ONE_LINE: f32 = 880.;
const PART_GAP: f32 = 32.;

pub fn screen(app: &App, cx: &mut Context) -> View {
    let name = with!([app] move || {
        let id = app.source.get();
        app.sources.with(|all| all.iter().find(|source| Some(source.id) == id).map(|source| source.name.clone()))
    });
    let effect = app.runtime.effect(with!([app] move || {
        if let Some(id) = app.source.get() {
            app.check_account(id);
        }
    }));
    cx.retain(effect);
    let about = text_signal(with!([app] move || match app.source.get().map_or(Load::Wait, |id| app.account(id)) {
        Load::Ready(account) => account.as_ref().as_ref().map(subscription).unwrap_or_default(),
        Load::Wait => String::new(),
        Load::Failed(_) => "Status unavailable".into(),
    }));
    let header = switch(name, |name, _| page_title(name.unwrap_or_default()));
    let header = column()
        .w_full()
        .gap(8.)
        .items_stretch()
        .child(header)
        .child(about.text_size(14.).line_height(20.).text_color(rgb(MUTED)));

    let part = |symbol: Icon, title: &'static str, about: &'static str, open: Box<dyn Fn()>| {
        entry(symbol, title, about, open).min_w(0.)
    };
    let columns = with!([app] move || {
        let columns = if content_width(&app) >= ONE_LINE { 4 } else { 2 };
        Styles::new().grid_cols(columns)
    });
    let browse = |kind: Kind| -> Box<dyn Fn()> { Box::new(with!([app] move || app.go(Route::Browse(kind)))) };
    let parts = div()
        .w_full()
        .grid()
        .gap_x(PART_GAP)
        .reactive_style(columns)
        .child(part(Icon::Tv, "Live TV", "Channels and streams", browse(Kind::Live)))
        .child(part(Icon::Film, "Movies", "Films", browse(Kind::Movie)))
        .child(part(Icon::Movies, "Series", "Episodic TV", browse(Kind::Series)))
        .child(part(
            Icon::Search,
            "Search",
            "Find anything in this playlist",
            Box::new(with!([app] move || app.search_in(None))),
        ));

    let lists = with!([app] move || {
        let wide = app.viewport.get().0 >= WIDE;
        if wide { Styles::new().flex_row().gap(40.) } else { Styles::new().flex_col().gap(40.) }
    });
    let [later, favorites] = [List::WatchLater, List::Favorites].map(|list| kept(app, list, cx));
    let lists = div()
        .w_full()
        .reactive_style(lists)
        .child(preview(app, List::WatchLater, "Nothing saved to Watch Later yet.", later.clone()))
        .child(preview(app, List::Favorites, "No favorites saved yet.", favorites.clone()));
    let ready = move || !later.with(Load::waits) && !favorites.with(Load::waits);
    let content = column().gap(40.).items_stretch().child(header).child(parts).child(lists);
    page_to_come(app, ready, app.offset(Spot::Source), content)
}

/// A part of the source: orange under the pointer, its arrow a little ahead.
fn entry(symbol: Icon, title: &'static str, about: &'static str, open: Box<dyn Fn()>) -> View {
    component(move |cx| {
        let over = cx.state(false);
        let part = while_on(cx, QUICK, Ease::Out, &over);
        let to_orange =
            |from: Shade| with!([part] move || Styles::new().text_color(mix(rgb(from), rgb(PRIMARY), part.get())));
        let arrow = with!([part] move || {
            Styles::new().translate(4. * part.get(), 0.).text_color(mix(fade(MUTED, 0.6), rgb(TEXT), part.get()))
        });
        plain(title)
            .flex_col()
            .h(128.)
            .py(20.)
            .items_stretch()
            .justify_between()
            .focus(|s| s.stroke(2., fade(PRIMARY, 0.5), StrokeAlign::Outside))
            .on_event(watch_pointer(over))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(icon_plain(symbol, 20.).reactive_style(to_orange(MUTED)))
                    .child(icon_plain(Icon::ChevronRight, 16.).reactive_style(arrow)),
            )
            .child(
                column()
                    .gap(4.)
                    .items_start()
                    .child(
                        text(title)
                            .text_size(20.)
                            .line_height(28.)
                            .font_weight(600)
                            .letter_spacing(-0.5)
                            .reactive_style(to_orange(TEXT)),
                    )
                    .child(muted(about, 14.).line_height(20.).truncate()),
            )
            .on_click(open)
    })
}

type Kept = Signal<Load<Vec<Listed>>>;

/// The titles of a list from this source only.
fn kept(app: &App, list: List, cx: &mut Context) -> Kept {
    app.watch(
        cx,
        with!([app] move || {
            app.version.get();
            let source = app.source.get();
            move |engine: &iptv_core::Engine| {
                let mut all = list.read(engine)?;
                all.retain(|entry| Some(entry.item.source_id) == source);
                Ok(all)
            }
        }),
    )
}

/// The last titles of a list.
fn preview(app: &App, list: List, nothing: &'static str, kept: Kept) -> View {
    let count = with!([kept] move || match kept.get() {
        Load::Ready(all) => format!("({})", all.len()),
        _ => String::new(),
    });
    let all =
        see_all("See all", format!("See all: {}", list.title())).on_click(with!([app] move || app.go(list.route())));
    let title = row()
        .w_full()
        .items_center()
        .justify_between()
        .child(
            row()
                .gap(6.)
                .items_center()
                .child(text(list.title()).text_size(18.).line_height(28.).font_weight(600).letter_spacing(-0.45))
                .child(text_signal(count).text_size(14.).text_color(rgb(MUTED))),
        )
        .child(all);
    let lines = switch_or_none(
        move || kept.get(),
        with!([app] move |kept: Load<Vec<Listed>>, _| match kept {
            Load::Wait => None,
            Load::Failed(error) => Some(muted(error, 14.).text_wrap(true)),
            Load::Ready(all) if all.is_empty() => Some(muted(nothing, 14.)),
            Load::Ready(all) => {
                let lines = Rc::clone(&all);
                let lines = lines.iter().take(PREVIEW).flat_map(|entry| [saved::line(&app, list, entry), divider()]);
                Some(column().w_full().items_stretch().child(divider()).children(lines.collect::<Vec<_>>()))
            }
        }),
    );
    column().flex_grow(1.).flex_basis(0.).min_w(0.).gap(16.).items_stretch().child(title).child(lines.w_full())
}
