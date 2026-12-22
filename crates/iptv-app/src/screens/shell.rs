//! The window around the screens: what it holds and its keys.
use super::{add_source, browse, form, header::header, home, player, saved, search, settings, sidebar::sidebar, title};
use crate::{
    app::{App, Peek, Route},
    ui::{rgb, *},
    with,
};
use zgx::{
    compose::prelude::*,
    input::{InputEvent, Key, PointerButton},
};

pub const SIDEBAR_WIDTH: f32 = 256.;
/// Folded to its icons.
pub const SIDEBAR_FOLDED: f32 = 48.;
/// A screen's margins, left and right.
pub const MARGINS: f32 = 80.;

/// The room right of the sidebar.
pub fn main_width(app: &App) -> f32 {
    let sidebar = if app.sidebar_folded.get() { SIDEBAR_FOLDED } else { SIDEBAR_WIDTH };
    app.viewport.get().0 - sidebar
}

pub fn shell(app: &App) -> View {
    let watching = with!([app] move || app.playback.playing.with(Option::is_some));
    // Heard by the document: a key counts even with nothing focused.
    let keys = with!([app] move |event: &InputEvent| {
        // The player covers the screens and has its own shortcuts.
        if app.editing.with_untracked(Option::is_some) || app.playback.playing.with_untracked(Option::is_some) {
            return;
        }
        match event {
            InputEvent::KeyDown { key: Key::Character(letter), modifiers, repeat: false } if modifiers.control => {
                match letter.as_str() {
                    "f" | "k" => app.go(Route::Search),
                    "b" => app.fold_sidebar(!app.sidebar_folded.get_untracked()),
                    _ => {}
                }
            }
            InputEvent::KeyDown { key: Key::ArrowLeft, modifiers, repeat: false } if modifiers.alt => app.back(),
            // The mouse's back button.
            InputEvent::PointerDown { button: PointerButton::Other(3 | 8), .. } => app.back(),
            _ => {}
        }
    });
    overlay()
        .w_full()
        .h_full()
        .bg(rgb(BACKGROUND))
        .text_color(rgb(TEXT))
        .font_family(SANS)
        .text_size(14.)
        .on_document_event(keys)
        .child(inside(app).w_full().h_full().reactive_style(move || match watching() {
            true => Styles::new().invisible(),
            false => Styles::new().visible(),
        }))
        .child(form::edit_source(app))
        .child(player::player(app))
        .child(zgx_components::toast_host())
}

fn inside(app: &App) -> View {
    let main = column().h_full().flex_grow(1.).flex_basis(0.).min_w(0.).child(header(app)).child(
        switch(
            with!([app] move || app.route.get()),
            with!([app] move |route, cx| match route {
                Route::Home => home::screen(&app),
                Route::Browse(kind) => browse::screen(&app, kind, cx),
                Route::Category { kind, id, name } => browse::category(&app, kind, id, name, cx),
                Route::Title(item) => title::screen(&app, item, cx),
                Route::Search => search::screen(&app, cx),
                Route::Favorites => saved::screen(&app, true, cx),
                Route::WatchLater => saved::screen(&app, false, cx),
                Route::Settings => settings::screen(&app, cx),
                Route::AddSource(kind) => add_source::screen(&app, kind, cx),
            }),
        )
        .flex_col()
        .items_stretch()
        .w_full()
        .flex_grow(1.)
        .flex_basis(0.),
    );
    row().w_full().h_full().items_stretch().child(sidebar(app)).child(main)
}
