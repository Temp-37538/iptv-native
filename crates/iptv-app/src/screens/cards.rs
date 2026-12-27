//! Posters, channels, and the grids they fill.
use super::{
    header::HEIGHT,
    shell::{MARGINS, TITLE_BAR, main_width},
};
use crate::{
    app::{App, List, Route, key},
    glide::smooth,
    media::growing_picture,
    motion::{Ease, pulsing, watch_pointer, while_on},
    ui::{rgb, *},
    with,
};
use iptv_core::{Item, Kind};
use std::{rc::Rc, time::Duration};
use zgx::{compose::prelude::*, reactive::Signal, theme::mix};

const GAP: f32 = 16.;
/// How long a poster takes to grow under the pointer.
pub const ZOOM: Duration = Duration::from_millis(300);

pub fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Live => "Channels",
        Kind::Movie => "Movies",
        Kind::Series => "Series",
    }
}

pub fn kind_icon(kind: Kind) -> Icon {
    match kind {
        Kind::Live => Icon::Tv,
        Kind::Movie => Icon::Film,
        Kind::Series => Icon::Series,
    }
}

/// What stands for a missing image.
pub fn placeholder(symbol: Icon, size: f32) -> impl Fn() -> View {
    move || row().bg(rgb(RAISED)).items_center().justify_center().child(icon(symbol, size, FAINT))
}

/// Opens a title's page, or a channel's, which plays.
pub fn open(app: &App, item: &Rc<Item>) {
    if item.kind == Kind::Live {
        let category = app.route.with_untracked(|route| match route {
            Route::Category { kind: Kind::Live, id, name } => Some((id.clone(), name.clone())),
            _ => None,
        });
        app.go(Route::Channel { item: item.clone(), category });
    } else {
        app.go(Route::Title(item.clone()));
    }
}

/// What is left for a page once the sidebar and the margins are taken.
pub fn content_width(app: &App) -> f32 {
    main_width(app) - MARGINS
}

/// How a grid is cut: its columns, and how wide each tile is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    kind: Kind,
    columns: usize,
    tile: f32,
}

impl Grid {
    /// The site's columns for a window this wide, and more in the widest,
    /// sharing `width`. Tiles grow
    /// by steps: the grid is not built again at each point of a resize.
    fn new(kind: Kind, window: f32, width: f32) -> Self {
        let columns = match (kind, window) {
            (Kind::Live, 2400.0..) => 12,
            (Kind::Live, 1920.0..) => 10,
            (Kind::Live, 1536.0..) => 8,
            (_, 2400.0..) => 10,
            (_, 1920.0..) => 8,
            (_, 1280.0..) => 6,
            (_, 1024.0..) => 5,
            _ => 4,
        };
        let tile = (width - GAP * (columns - 1) as f32) / columns as f32;
        Self { kind, columns, tile: ((tile / 4.).floor() * 4.).max(40.) }
    }

    fn of(app: &App, kind: Kind) -> Self {
        Self::new(kind, app.viewport.get().0, content_width(app))
    }

    /// The room between two tiles for a row to fill `width`.
    fn spacing(self, width: f32) -> f32 {
        ((width - self.columns as f32 * self.tile) / (self.columns - 1) as f32).max(0.)
    }

    /// From the top of a row to the top of the next one.
    fn row_height(self) -> f32 {
        match self.kind {
            // The logo, the name on one line.
            Kind::Live => (self.tile * 9. / 16.).round() + 8. + 20. + 24.,
            // The poster, the name on two lines.
            _ => self.tile * 1.5 + 8. + 35. + GAP,
        }
    }

    fn tile(self, app: &App, item: &Rc<Item>) -> View {
        match self.kind {
            Kind::Live => channel_tile(app, item, self.tile),
            _ => poster(app, item, self.tile),
        }
    }

    fn row(self, app: &App, tiles: Vec<View>) -> View {
        row()
            .w_full()
            .items_start()
            .reactive_style(with!([app] move || Styles::new().gap(self.spacing(content_width(&app)))))
            .children(tiles)
    }
}

/// A poster that grows within its frame, by 5 % once `zoom` is 1.
pub fn growing_poster(
    app: &App,
    item: &Item,
    (width, height): (f32, f32),
    missing: impl Fn() -> View + 'static,
    zoom: Signal<f32>,
) -> View {
    let image = growing_picture(app, item.image.as_deref(), ObjectFit::Cover, (width, height), missing, zoom);
    div().size(width, height).rounded(11.).overflow_hidden().child(image)
}

fn growing_logo(app: &App, item: &Item, (width, height): (f32, f32), zoom: Signal<f32>) -> View {
    let missing = || row().items_center().justify_center().child(icon(Icon::Tv, 40., FAINT));
    let size = (width * 0.7, width * 0.7);
    row().size(width, height).items_center().justify_center().bg(fade(RAISED, 0.6)).child(growing_picture(
        app,
        item.image.as_deref(),
        ObjectFit::Contain,
        size,
        missing,
        zoom,
    ))
}

/// A title at the size of a poster. A channel's logo stands in the middle.
pub fn poster(app: &App, item: &Rc<Item>, width: f32) -> View {
    let (app, item) = (app.clone(), item.clone());
    component(move |cx| {
        let over = cx.state(false);
        let zoom = while_on(cx, ZOOM, Ease::Out, &over);
        let mark = key(&item);
        let height = width * 1.5;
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
        plain(item.name.clone())
            .flex_col()
            .items_start()
            .w(width)
            .shrink_0()
            .gap(8.)
            .on_event(watch_pointer(over))
            // The name is orange halfway through.
            .reactive_style(with!([zoom] move || {
                Styles::new().text_color(mix(rgb(TEXT), rgb(PRIMARY), (zoom.get() * 2.).min(1.)))
            }))
            .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside).rounded(12.))
            .child(
                div()
                    .relative()
                    .size(width, height)
                    .rounded(12.)
                    .overflow_hidden()
                    .border_1()
                    .border_color(fade(BORDER, 0.3))
                    .child(match item.kind {
                        Kind::Live => growing_logo(&app, &item, (width - 2., height - 2.), zoom),
                        _ => growing_poster(
                            &app,
                            &item,
                            (width - 2., height - 2.),
                            placeholder(kind_icon(item.kind), 40.),
                            zoom,
                        ),
                    })
                    .child(favorite),
            )
            .child(
                text(item.name.clone())
                    .w_full()
                    .text_size(14.)
                    .line_height(17.5)
                    .font_weight(500)
                    .text_wrap(true)
                    .line_clamp(2),
            )
            .on_click(with!([app, item] move || open(&app, &item)))
    })
}

/// A channel in the grid: its logo carries the tile, its name and its number
/// are under it.
pub fn channel_tile(app: &App, item: &Rc<Item>, width: f32) -> View {
    let (app, item) = (app.clone(), item.clone());
    let height = (width * 9. / 16.).round();
    // The site's padding is 18 % of the width, on the four sides.
    let logo = (width * 0.64, height - width * 0.36);
    component(move |cx| {
        let over = cx.state(false);
        let lit = while_on(cx, Duration::from_millis(200), Ease::Out, &over);
        let mark = key(&item);
        let favorite = with!([app, mark] move || app.favorites.with(|keys| keys.contains(&mark)));
        // Channels have no page of their own: the heart is here.
        let heart = switch_or_none(
            with!([over] move || (over.get(), favorite())),
            with!([app, item] move |(over, on), _| {
                let label = if on { "Remove from Favorites" } else { "Add to Favorites" };
                let symbol = if on { icon_filled(Icon::Heart, 14., PRIMARY) } else { icon(Icon::Heart, 14., MUTED) };
                (over || on).then(|| {
                    plain(label)
                        .absolute()
                        .top(6.)
                        .right(6.)
                        .size(28., 28.)
                        .rounded(6.)
                        .items_center()
                        .justify_center()
                        .bg(fade(BACKGROUND, 0.75))
                        .child(symbol)
                        .on_click(with!([app, item] move || app.put_in_list(&item, List::Favorites, !on)))
                })
            }),
        );
        let number = item.number.filter(|number| *number > 0);
        div()
            .relative()
            .w(width)
            .shrink_0()
            .on_event(watch_pointer(over))
            .child(
                plain(item.name.clone())
                    .flex_col()
                    .w(width)
                    .gap(8.)
                    .items_stretch()
                    .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside).rounded(6.))
                    .child(
                        row()
                            .w(width)
                            .h(height)
                            .rounded(6.)
                            .items_center()
                            .justify_center()
                            .reactive_style(with!([lit] move || Styles::new().bg(fade(RAISED, 0.4 + 0.4 * lit.get()))))
                            .child(growing_picture(
                                &app,
                                item.image.as_deref(),
                                ObjectFit::Contain,
                                logo,
                                || row().items_center().justify_center().child(icon(Icon::Tv, 24., FAINT)),
                                lit,
                            )),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(8.)
                            .items_center()
                            .child(
                                text(item.name.clone())
                                    .flex_grow(1.)
                                    .flex_basis(0.)
                                    .min_w(0.)
                                    .text_size(14.)
                                    .line_height(20.)
                                    .font_weight(500)
                                    .truncate(),
                            )
                            .when_some(number, |view, number| view.child(muted(number.to_string(), 12.).shrink_0())),
                    )
                    .on_click(with!([app, item] move || open(&app, &item))),
            )
            .child(heart)
    })
}

/// The tiles of a category, only those in sight being built.
pub fn grid(
    app: &App,
    kind: Kind,
    items: Signal<Vec<Rc<Item>>>,
    offset: Signal<f32>,
    more: impl Fn() + Clone + 'static,
) -> View {
    let app = app.clone();
    let previous = std::cell::Cell::new(None::<Grid>);
    switch(with!([app] move || Grid::of(&app, kind)), move |grid, _| {
        // The same titles stay in sight when the window changes size.
        if let Some(before) = previous.replace(Some(grid)) {
            let first = offset.with_untracked(|offset| offset / before.row_height()) * before.columns as f32;
            offset.set(first / grid.columns as f32 * grid.row_height());
        }
        let build = with!([app, items] move |_: Signal<usize>, (at, ids): (usize, Vec<String>), _: &mut Context| {
            let tiles = items.with_untracked(|items| {
                items.iter().skip(at * grid.columns).take(ids.len()).map(|item| grid.tile(&app, item)).collect()
            });
            grid.row(&app, tiles).px(40.).h(grid.row_height())
        });
        let rows = virtual_list(
            offset.clone(),
            grid.row_height(),
            2,
            with!([items] move || items.with(Vec::len).div_ceil(grid.columns)),
            // The last row fills up when the next page comes, and any row may
            // change with a new catalogue.
            with!([items] move |at| {
                let row = |items: &Vec<Rc<Item>>| {
                    items.iter().skip(at * grid.columns).take(grid.columns).map(|item| item.id.clone()).collect()
                };
                (at, items.with(row))
            }),
            build,
        )
        .on_end(1500., more.clone())
        .scrollbar_style(edge_bar())
        .w_full()
        .h_full();
        smooth(offset.clone(), rows)
    })
    .w_full()
    .flex_grow(1.)
    .flex_basis(0.)
}

/// What a category's page has above its tiles, and a little more.
const ABOVE_TILES: f32 = TITLE_BAR + HEIGHT + 220.;

/// Scrolls the grid to the tile `at`, no further than it takes.
pub fn bring_in_sight(app: &App, kind: Kind, at: usize, offset: &Signal<f32>) {
    let grid = Grid::of(app, kind);
    let height = app.viewport.get().1 - ABOVE_TILES;
    offset.update(|offset| {
        *offset = nearest(*offset, (at / grid.columns) as f32 * grid.row_height(), grid.row_height(), height)
    });
}

/// The offset nearest to `offset` that shows a row whole in `height`.
fn nearest(offset: f32, top: f32, row: f32, height: f32) -> f32 {
    offset.max(top + row - height).min(top)
}

/// The tiles of a category that loads.
pub fn waiting_grid(app: &App, kind: Kind) -> View {
    let grid = Grid::of(app, kind);
    let picture = if kind == Kind::Live { (grid.tile * 9. / 16.).round() } else { grid.tile * 1.5 };
    let tile = || {
        column()
            .w(grid.tile)
            .h(grid.row_height())
            .gap(8.)
            .child(block(grid.tile, picture, if kind == Kind::Live { 6. } else { 12. }))
            .child(block(grid.tile * 0.7, 14., 4.))
    };
    let rows = (0..3).map(|_| grid.row(app, (0..grid.columns).map(|_| tile()).collect()).px(40.));
    pulsing(column().w_full().accessible_label("Loading").children(rows.collect::<Vec<_>>()))
}

/// A few tiles laid out in the page, which scrolls.
pub fn tile_rows(app: &App, kind: Kind, items: Vec<Rc<Item>>) -> View {
    let app = app.clone();
    switch(with!([app] move || Grid::of(&app, kind)), move |grid, _| {
        let rows = items.chunks(grid.columns).map(|items| {
            let tiles = items.iter().map(|item| grid.tile(&app, item)).collect();
            grid.row(&app, tiles).h(grid.row_height())
        });
        column().w_full().children(rows.collect::<Vec<_>>())
    })
    .w_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_has_the_columns_of_the_site() {
        let columns = |kind, window| Grid::new(kind, window, window - 300.).columns;
        let windows = [940., 1024., 1280., 1536., 1920., 2560.];
        assert_eq!(windows.map(|window| columns(Kind::Movie, window)), [4, 5, 6, 6, 8, 10]);
        assert_eq!(windows.map(|window| columns(Kind::Live, window)), [4, 5, 6, 8, 10, 12]);
    }

    #[test]
    fn a_tile_comes_in_sight_by_the_shortest_way() {
        // Already there, above, below, and in too low a window.
        assert_eq!(nearest(100., 200., 150., 500.), 100.);
        assert_eq!(nearest(1000., 200., 150., 500.), 200.);
        assert_eq!(nearest(0., 900., 150., 500.), 550.);
        assert_eq!(nearest(0., 900., 150., 100.), 900.);
    }

    #[test]
    fn a_row_fills_the_width() {
        for width in [640., 983., 1500.] {
            let grid = Grid::new(Kind::Movie, 1280., width);
            let used = grid.columns as f32 * grid.tile + (grid.columns - 1) as f32 * grid.spacing(width);
            assert!((used - width).abs() < 0.01, "{used}");
            assert!((GAP..GAP + 5.).contains(&grid.spacing(width)));
        }
    }
}
