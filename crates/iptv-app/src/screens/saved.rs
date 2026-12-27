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
use zgx::{compose::prelude::*, reactive::Signal};

/// A line and the divider under it.
const LINE: f32 = 84. + 1.;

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
    let offset = app.offset(if favorites { Spot::Favorites } else { Spot::WatchLater });
    let ready = with!([answer] move || !answer.with(Load::waits));
    let lines = loaded(
        answer,
        with!([app, offset] move |entries: Rc<Vec<Listed>>, _| {
            if entries.is_empty() {
                return row();
            }
            let count = entries.len();
            let cell = with!([app] move |at: usize| {
                column().w_full().items_stretch().child(line(&app, list, &entries[at])).child(divider())
            });
            let columns = with!([app] move || columns(content_width(&app)));
            in_sight(&offset, columns, count, cell)
        }),
    );
    let content = column().gap(24.).items_stretch().child(page_header(list.title(), text_signal(about))).child(lines);
    div()
        .relative()
        .flex_col()
        .w_full()
        .h_full()
        .items_stretch()
        .child(nothing.absolute().left(0.).top(0.).w_full().h_full())
        .child(page_to_come(app, ready, offset, content))
}

/// `in_columns`, only the lines in sight of the page being built.
fn in_sight(
    offset: &Signal<f32>,
    columns: impl Fn() -> usize + 'static,
    count: usize,
    cell: impl Fn(usize) -> View + 'static,
) -> View {
    let (offset, cell) = (offset.clone(), Rc::new(cell));
    switch(columns, move |columns, _| {
        let build = with!([cell] move |_: Signal<usize>, line: usize, _: &mut Context| {
            let first = line * columns;
            columns_row(columns, (first..count.min(first + columns)).map(|at| cell(at)).collect()).h(LINE)
        });
        let lines = count.div_ceil(columns);
        virtual_list(offset.clone(), LINE, 4, move || lines, |line| line, build).virtualize_in_ancestor().w_full()
    })
    .w_full()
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
        .h(LINE - 1.)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Peek;
    use std::cell::RefCell;
    use zgx::widgets::Ui;

    struct Page {
        ui: Ui,
        offset: Signal<f32>,
        columns: Signal<usize>,
        count: Signal<usize>,
        built: Rc<RefCell<Vec<usize>>>,
    }

    impl Page {
        /// A header of 100 points, then `count` entries, in a page of 600.
        fn new(count: usize) -> Self {
            let mut ui = Ui::new(1000., 600.);
            let (offset, columns, count) = (ui.signal(0.), ui.signal(1), ui.signal(count));
            let built = Rc::new(RefCell::new(Vec::new()));
            let lines = switch(
                with!([count] move || count.get()),
                with!([offset, columns, built] move |count, _| {
                    let cell = with!([built] move |at| {
                        built.borrow_mut().push(at);
                        div().w_full().h(LINE)
                    });
                    in_sight(&offset, with!([columns] move || columns.get()), count, cell)
                }),
            );
            let content = column().w_full().child(div().h(100.)).child(lines.w_full());
            ui.mount(scroll(offset.clone()).w(1000.).h(600.).child(content));
            let mut page = Self { ui, offset, columns, count, built };
            page.draw();
            page
        }

        fn draw(&mut self) {
            // What a frame changes may ask for another one.
            for _ in 0..3 {
                self.ui.prepare_frame();
            }
        }

        fn built(&self) -> Vec<usize> {
            let mut built = self.built.take();
            built.sort_unstable();
            built.dedup();
            built
        }
    }

    #[test]
    fn only_the_lines_in_sight_are_built() {
        let mut page = Page::new(2100);
        let top = page.built();
        assert!(top.starts_with(&[0, 1, 2, 3, 4, 5]) && top.len() < 20, "{top:?}");
        page.offset.set(100. + 1000. * LINE);
        page.draw();
        let middle = page.built();
        assert!(middle.contains(&1000) && middle.contains(&1007) && middle.len() < 25, "{middle:?}");
    }

    #[test]
    fn every_entry_is_reached_whatever_the_columns() {
        for columns in 1..=3 {
            let mut page = Page::new(20);
            page.columns.set(columns);
            page.draw();
            page.offset.set(f32::MAX);
            page.draw();
            let lines = 20_usize.div_ceil(columns) as f32;
            assert_eq!(page.offset.get_untracked(), (100. + lines * LINE - 600.).max(0.), "{columns}");
            assert_eq!(page.built(), (0..20).collect::<Vec<_>>(), "{columns}");
        }
    }

    #[test]
    fn a_change_keeps_the_place() {
        let mut page = Page::new(2100);
        page.offset.set(5000.);
        page.draw();
        for count in [2099, 2100] {
            page.built();
            page.count.set(count);
            page.draw();
            assert_eq!(page.offset.get_untracked(), 5000.);
            let built = page.built();
            assert!(built.contains(&60) && built.len() < 25, "{built:?}");
        }
    }

    #[test]
    fn a_list_that_gets_short_shows_its_end() {
        let mut page = Page::new(2100);
        page.offset.set(100_000.);
        page.draw();
        page.built();
        page.count.set(10);
        page.draw();
        assert_eq!(page.built(), (0..10).collect::<Vec<_>>());
        page.count.set(0);
        page.draw();
        assert!(page.built().is_empty());
    }
}
