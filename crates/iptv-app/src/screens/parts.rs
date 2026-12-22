//! What the site's pages have in common: their titles, their small buttons,
//! their fields.
use crate::{
    ui::{rgb, *},
    with,
};
use zgx::{
    compose::prelude::*,
    input::{EventContext, InputEvent},
    reactive::Signal,
};

/// The widest a page of text or of lines gets.
pub const NARROW: f32 = 896.;

/// A page that scrolls as a whole, no wider than its text needs.
pub fn narrow_page(offset: Signal<f32>, content: View) -> View {
    page(offset, column().items_start().child(content.w_full().max_w(NARROW)))
}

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
    plain(label)
        .h(32.)
        .px(10.)
        .rounded(6.)
        .shrink_0()
        .items_center()
        .justify_center()
        .text_color(rgb(MUTED))
        .hover(|s| s.bg(fade(RAISED, 0.5)).text_color(rgb(TEXT)))
        .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
        .child(text(label.to_owned()).text_size(14.).font_weight(500))
}

/// A small square button with an icon.
pub fn ghost_icon(symbol: Icon, size: f32, label: &str) -> View {
    icon_button(symbol, label).size(size, size).rounded(6.)
}

pub fn outline(symbol: Icon, label: &str) -> View {
    secondary(Some(symbol), label)
        .h(32.)
        .px(10.)
        .gap(4.)
        .rounded(6.)
        .bg(fade(RAISED, 0.3))
        .border_color(rgb(RAISED))
        .hover(|s| s.bg(fade(RAISED, 0.5)))
}

/// The site's search field, in a page.
pub fn page_search(label: &str, value: Signal<String>, height: f32) -> View {
    search_field(label, value, height).rounded(6.).px(10.).gap(8.).bg(fade(RAISED, 0.3)).border_color(rgb(RAISED))
}

/// Keeps in `over` whether the pointer is on the view.
pub fn watch_pointer(over: Signal<bool>) -> impl FnMut(&mut EventContext) {
    with!([over] move |event| match event.event {
        InputEvent::PointerEnter => {
            over.set(true);
        }
        InputEvent::PointerLeave => {
            over.set(false);
        }
        _ => {}
    })
}

/// `1 titre`, `2 titres`
pub fn counted(count: u64, one: &str, many: &str) -> String {
    format!("{} {}", thousands(count), if count < 2 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_agrees_with_its_word() {
        assert_eq!(counted(0, "titre", "titres"), "0 titre");
        assert_eq!(counted(1, "titre", "titres"), "1 titre");
        assert_eq!(counted(1200, "titre", "titres"), "1\u{a0}200 titres");
    }
}
