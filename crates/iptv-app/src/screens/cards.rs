//! Posters, channels, and the grids they fill.
use super::shell::{MARGINS, SIDEBAR_WIDTH};
use crate::{
    app::{App, Peek, Route, key},
    media::picture,
    ui::{rgb, *},
    with,
};
use iptv_core::{Item, Kind};
use std::rc::Rc;
use zgx::{compose::prelude::*, reactive::Signal};

pub const POSTER: (f32, f32) = (156., 234.);
const GAP: f32 = 18.;
const POSTER_ROW: f32 = POSTER.1 + 62.;
const CHANNEL_ROW: f32 = 68.;

pub fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Live => "Direct",
        Kind::Movie => "Films",
        Kind::Series => "Séries",
    }
}

pub fn kind_icon(kind: Kind) -> Icon {
    match kind {
        Kind::Live => Icon::Tv,
        Kind::Movie => Icon::Movies,
        Kind::Series => Icon::Series,
    }
}

/// What stands for a missing image.
pub fn placeholder(symbol: Icon, size: f32) -> impl Fn() -> View {
    move || row().bg(rgb(RAISED)).items_center().justify_center().child(icon(symbol, size, FAINT))
}

/// Opens a title's page, or plays a channel.
pub fn open(app: &App, item: &Rc<Item>) {
    if item.kind == Kind::Live {
        app.play(item.source_id, &item.name, iptv_core::Target::Live { id: item.id.clone() });
    } else {
        app.go(Route::Title(item.clone()));
    }
}

pub fn poster(app: &App, item: &Rc<Item>, available: bool) -> View {
    let mark = key(item);
    let favorite = switch_or_none(with!([app] move || app.favorites.with(|keys| keys.contains(&mark))), |on, _| {
        on.then(|| {
            row()
                .absolute()
                .top(8.)
                .right(8.)
                .size(26., 26.)
                .rounded(13.)
                .bg(fade(BACKGROUND, 0.75))
                .items_center()
                .justify_center()
                .child(icon_filled(Icon::Heart, 13., PRIMARY))
        })
    });
    let rating = item.rating.filter(|rating| *rating > 0.).map(|rating| {
        row()
            .gap(5.)
            .items_center()
            .child(icon_filled(Icon::Star, 11., GOLD))
            .child(muted(format!("{rating:.1}").replace('.', ","), 12.))
    });
    plain(item.name.clone())
        .flex_col()
        .items_start()
        .w(POSTER.0)
        .shrink_0()
        .gap(8.)
        .when(!available, |view| view.opacity(0.45))
        .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside).rounded(12.))
        .child(
            div()
                .relative()
                .size(POSTER.0, POSTER.1)
                .rounded(12.)
                .border_1()
                .border_color(rgb(BORDER))
                .hover(|s| s.brightness(1.12).border_color(rgb(PRIMARY)))
                .child(picture(
                    app,
                    item.image.as_deref(),
                    ObjectFit::Cover,
                    (POSTER.0 - 2., POSTER.1 - 2.),
                    11.,
                    placeholder(kind_icon(item.kind), 30.),
                ))
                .child(favorite),
        )
        .child(
            column()
                .w_full()
                .gap(3.)
                .child(text(item.name.clone()).w_full().text_size(13.).font_weight(500).truncate())
                .when_some(rating, |view, rating| view.child(rating)),
        )
        .on_click(with!([app, item] move || if available { open(&app, &item) }))
}

/// A channel on a line: its number, its logo, its name.
pub fn channel(app: &App, item: &Rc<Item>, click: impl FnMut() + 'static) -> View {
    let mark = key(item);
    row()
        .w_full()
        .h(60.)
        .px(12.)
        .gap(14.)
        .items_center()
        .rounded(12.)
        .child(muted(item.number.map(|number| number.to_string()).unwrap_or_default(), 12.).w(40.).truncate())
        .child(row().size(64., 40.).rounded(8.).bg(rgb(CARD)).items_center().justify_center().shrink_0().child(
            picture(app, item.image.as_deref(), ObjectFit::Contain, (56., 32.), 4., || {
                row().items_center().justify_center().child(icon(Icon::Tv, 18., FAINT))
            }),
        ))
        .child(text(item.name.clone()).flex_grow(1.).flex_basis(0.).text_size(14.).font_weight(500).truncate())
        .child(switch_or_none(with!([app] move || app.favorites.with(|keys| keys.contains(&mark))), |on, _| {
            on.then(|| icon_filled(Icon::Heart, 13., PRIMARY))
        }))
        .cursor(Cursor::Pointer)
        .role(zgx::semantics::Role::Button)
        .accessible_label(item.name.clone())
        .on_click(click)
}

pub fn columns(width: f32) -> usize {
    (((width + GAP) / (POSTER.0 + GAP)) as usize).max(1)
}

/// How many points separate two posters for a row to fill the width.
fn spacing(width: f32, columns: usize) -> f32 {
    if columns < 2 { GAP } else { ((width - columns as f32 * POSTER.0) / (columns - 1) as f32).clamp(GAP, 60.) }
}

/// Posters in as many columns as fit in `width`, only those in sight being
/// built.
pub fn poster_grid(
    app: &App,
    items: Signal<Vec<Rc<Item>>>,
    offset: Signal<f32>,
    width: impl Fn() -> f32 + Clone + 'static,
    more: impl Fn() + Clone + 'static,
) -> View {
    let app = app.clone();
    let previous = std::cell::Cell::new(None::<usize>);
    switch(with!([width] move || columns(width())), move |columns, _| {
        // The same titles stay in sight when the window changes size.
        if let Some(before) = previous.replace(Some(columns)) {
            offset.set(offset.get_untracked() * before as f32 / columns as f32);
        }
        let build = with!([app, items, width] move |_: Signal<usize>, (at, count): (usize, usize), _: &mut Context| {
            let first = at * columns;
            let posters: Vec<View> = items.with_untracked(|items| {
                items.iter().skip(first).take(count).map(|item| poster(&app, item, true)).collect()
            });
            row()
                .w_full()
                .h(POSTER_ROW)
                .reactive_style(with!([width] move || Styles::new().gap(spacing(width(), columns))))
                .children(posters)
        });
        virtual_list(
            offset.clone(),
            POSTER_ROW,
            2,
            with!([items] move || items.with(Vec::len).div_ceil(columns)),
            // The last row fills up when the next page comes.
            with!([items] move |at| (at, items.with(Vec::len).saturating_sub(at * columns).min(columns))),
            build,
        )
        .on_end(1500., more.clone())
        .scrollbar_style(thin_bar())
        .w_full()
        .h_full()
    })
    .w_full()
    .flex_grow(1.)
    .flex_basis(0.)
}

/// A few posters laid out in the page, which scrolls.
pub fn poster_rows(app: &App, items: Vec<(Rc<Item>, bool)>) -> View {
    let app = app.clone();
    let width = with!([app] move || app.viewport.get().0 - SIDEBAR_WIDTH - MARGINS);
    switch(with!([width] move || columns(width())), move |columns, _| {
        let row_of = |items: &[(Rc<Item>, bool)]| {
            row()
                .w_full()
                .items_start()
                .reactive_style(with!([width] move || Styles::new().gap(spacing(width(), columns))))
                .children(items.iter().map(|(item, available)| poster(&app, item, *available)).collect::<Vec<_>>())
        };
        column().w_full().gap(24.).children(items.chunks(columns).map(row_of).collect::<Vec<_>>())
    })
    .w_full()
}

/// Channels, only those in sight being built.
pub fn channel_list(app: &App, items: Signal<Vec<Rc<Item>>>, offset: Signal<f32>, more: impl Fn() + 'static) -> View {
    let build = with!([app] move |_: Signal<usize>, id: Rc<Item>, _: &mut Context| {
        let mine = id.clone();
        let play = with!([app, id] move || { open(&app, &id); });
        channel(&app, &id, with!([app, id] move || { app.channel.set(Some(id.clone())); }))
            .on_event(move |event| {
                if let zgx::input::InputEvent::PointerDown { .. } = &event.event
                    && event.click_count() == 2
                {
                    play();
                }
            })
            .reactive_style(with!([app] move || {
                let chosen = app.channel.with(|channel| channel.as_ref().is_some_and(|c| c.id == mine.id));
                if chosen { Styles::new().bg(rgb(RAISED)) } else { Styles::new() }
            }))
            .hover(|s| s.bg(rgb(CARD)))
    });
    virtual_list(
        offset,
        CHANNEL_ROW,
        6,
        with!([items] move || items.with(Vec::len)),
        with!([items] move |at| ByRef(items.with(|items| items[at].clone()))),
        move |at, ByRef(item), cx| build(at, item, cx),
    )
    .on_end(1200., more)
    .scrollbar_style(thin_bar())
    .w_full()
    .flex_grow(1.)
    .flex_basis(0.)
}

/// A title as a key: the same one is the same line.
#[derive(Clone)]
struct ByRef(Rc<Item>);
impl PartialEq for ByRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for ByRef {}
impl std::hash::Hash for ByRef {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        Rc::as_ptr(&self.0).hash(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_fills_the_width() {
        assert_eq!(columns(100.), 1);
        assert_eq!(columns(POSTER.0 * 2. + GAP), 2);
        let width = 1000.;
        let count = columns(width);
        let used = count as f32 * POSTER.0 + (count - 1) as f32 * spacing(width, count);
        assert!((used - width).abs() < 0.01, "{used}");
    }
}
