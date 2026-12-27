//! What the site's pages have in common: their titles, their small buttons,
//! their fields.
use crate::{
    app::App,
    motion::on_hover,
    ui::{rgb, *},
    with,
};
use iptv_core::{Kind, Target};
use std::time::Duration;
use zgx::{compose::prelude::*, platform::PlatformService, reactive::Signal, scene::Color, theme::mix};

/// The widest a text and its picture get.
pub const NARROW: f32 = 896.;

/// `count` cells on as many columns as asked, read line by line.
pub fn in_columns(columns: impl Fn() -> usize + 'static, count: usize, cell: impl Fn(usize) -> View + 'static) -> View {
    switch(columns, move |columns, _| {
        let lines = (0..count)
            .step_by(columns)
            .map(|first| columns_row(columns, (first..count.min(first + columns)).map(&cell).collect()));
        column().w_full().items_stretch().children(lines.collect::<Vec<_>>())
    })
    .w_full()
}

/// A line of `columns` cells as wide as each other, the last ones left empty
/// when there are fewer.
pub fn columns_row(columns: usize, cells: Vec<View>) -> View {
    let mut cells = cells.into_iter();
    let places = (0..columns).map(|_| {
        let place = div().flex_col().items_stretch().flex_grow(1.).flex_basis(0.).min_w(0.);
        place.when_some(cells.next(), |place, cell| place.child(cell))
    });
    row().w_full().gap(COLUMN_GAP).children(places.collect::<Vec<_>>())
}

const COLUMN_GAP: f32 = 32.;

pub fn page_title(title: impl Into<String>) -> View {
    serif(title, 48.).line_height(50.4).letter_spacing(-1.2).heading(1)
}

/// A page's title and what it holds.
pub fn page_header(title: impl Into<String>, about: View) -> View {
    column()
        .w_full()
        .gap(8.)
        .items_stretch()
        .child(page_title(title))
        .child(about.text_size(14.).text_color(rgb(MUTED)))
}

pub fn section_title(title: &str) -> View {
    serif(title, 24.).line_height(32.).letter_spacing(-0.6).heading(2)
}

/// A line between two rows of a list.
pub fn divider() -> View {
    div().w_full().h(1.).bg(fade(BORDER, 0.5))
}

/// A button with nothing around its label until the pointer is on it.
pub fn ghost(label: &str) -> View {
    let view = plain(label)
        .h(32.)
        .px(10.)
        .rounded(6.)
        .shrink_0()
        .items_center()
        .justify_center()
        .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
        .child(text(label.to_owned()).text_size(14.).font_weight(500));
    on_hover(view, |part| Styles::new().bg(fade(RAISED, 0.5 * part)).text_color(mix(rgb(MUTED), rgb(TEXT), part)))
}

/// A small square button with an icon.
pub fn ghost_icon(symbol: Icon, size: f32, label: &str) -> View {
    icon_button(symbol, label).size(size, size).rounded(6.)
}

/// The way from a few titles to all of them. `label` says which they are.
pub fn see_all(shown: &str, label: String) -> View {
    plain(label).text_color(rgb(MUTED)).hover(|s| s.text_color(rgb(TEXT))).child(text(shown.to_owned()).text_size(14.))
}

pub fn outline(symbol: Icon, label: &str) -> View {
    secondary_on(Some(symbol), label, fade(RAISED, 0.3), fade(RAISED, 0.5))
        .h(32.)
        .px(10.)
        .gap(4.)
        .border_color(rgb(RAISED))
}

/// Copies the address of a content for another player. That address holds the
/// account, so it is read on a click and never shown.
pub fn copy_link(app: &App, source: i64, target: Target, color: Color) -> View {
    let app = app.clone();
    component(move |cx| {
        let platform = cx.service::<PlatformService>();
        let copied = cx.state(false);
        let copy = with!([copied] move || {
            let (platform, copied, target) = (platform.clone(), copied.clone(), target.clone());
            let page = match &target {
                Target::Live { id } | Target::CatchUp { id, .. } => (source, Kind::Live, id.clone()),
                Target::Movie { id } => (source, Kind::Movie, id.clone()),
                Target::Episode { series_id, .. } => (source, Kind::Series, series_id.clone()),
            };
            app.when(
                app.read_page(page, move |engine| engine.link(source, &target)),
                move |app, link| {
                    let link = match link {
                        Ok(link) => link,
                        Err(error) => return app.warn("Something went wrong", error),
                    };
                    if !platform.0.set_clipboard_text(link.reveal().to_owned()) {
                        return app.warn("Something went wrong", "Could not copy the stream link.".into());
                    }
                    copied.set(true);
                    app.tasks.spawn(async move {
                        zgx::timer::sleep(Duration::from_millis(1500)).await;
                        copied.set(false);
                    });
                },
            );
        });
        switch(
            move || copied.get(),
            move |copied, _| {
                let (symbol, label, color) = match copied {
                    true => (Icon::ClipboardCheck, "Copied", rgb(TEXT)),
                    false => (Icon::Clipboard, "Copy link to read in another player", color),
                };
                small(label).child(icon_plain(symbol, 16.).text_color(color)).on_click(copy.clone()).tooltip(label)
            },
        )
    })
}

/// The site's search field, in a page.
pub fn page_search(label: &str, value: Signal<String>, height: f32) -> View {
    search_field(label, value, height).rounded(6.).px(10.).gap(8.).bg(fade(RAISED, 0.3)).border_color(rgb(RAISED))
}

/// `1 title`, `2 titles`
pub fn counted(count: u64, one: &str, many: &str) -> String {
    format!("{} {}", thousands(count), if count == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_agrees_with_its_word() {
        assert_eq!(counted(0, "title", "titles"), "0 titles");
        assert_eq!(counted(1, "title", "titles"), "1 title");
        assert_eq!(counted(1200, "title", "titles"), "1,200 titles");
    }
}
