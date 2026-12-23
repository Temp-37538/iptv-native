//! The window around the screens: what it holds and its keys.
use super::{
    add_source, browse, channel, form, header::header, home, player, saved, search, settings, sidebar::sidebar, source,
    title, welcome,
};
use crate::{
    app::{App, Peek, Route},
    motion::{Ease, follow},
    setup::Stage,
    toaster,
    ui::{rgb, *},
    with,
};
use std::time::Duration;
use zgx::{
    compose::prelude::*,
    input::{InputEvent, Key, PointerButton},
};

pub const SIDEBAR_WIDTH: f32 = 256.;
/// Folded to its icons.
pub const SIDEBAR_FOLDED: f32 = 48.;
/// The strip above everything, for the window's own buttons and to move it.
pub const TITLE_BAR: f32 = 32.;
/// The buttons on the side of a mouse, as zgx numbers them everywhere.
const MOUSE_BACK: PointerButton = PointerButton::Other(4);
const MOUSE_FORWARD: PointerButton = PointerButton::Other(5);
/// A screen's margins, left and right.
pub const MARGINS: f32 = 80.;

/// The room right of the sidebar.
pub fn main_width(app: &App) -> f32 {
    app.viewport.get().0 - app.sidebar_width.get()
}

pub fn shell(app: &App) -> View {
    let watching = with!([app] move || app.player_covers());
    // Heard by the document: a key counts even with nothing focused.
    let keys = with!([app] move |event: &InputEvent| {
        // There is nothing to go to yet.
        if app.setup.open.get_untracked() {
            return;
        }
        if app.editing.with_untracked(Option::is_some) || app.deleting.with_untracked(Option::is_some) {
            return;
        }
        // The player covers the screens and has its own shortcuts.
        if app.runtime.untracked(|| app.player_covers()) {
            if matches!(event, InputEvent::PointerDown { button: MOUSE_BACK, .. }) {
                app.leave_player();
            }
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
            InputEvent::KeyDown { key: Key::ArrowRight, modifiers, repeat: false } if modifiers.alt => app.forward(),
            InputEvent::PointerDown { button: MOUSE_BACK, .. } => app.back(),
            InputEvent::PointerDown { button: MOUSE_FORWARD, .. } => app.forward(),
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
        .child(content(app).w_full().h_full().reactive_style(move || match watching() {
            true => Styles::new().invisible(),
            false => Styles::new().visible(),
        }))
        .child(form::edit_source(app))
        .child(form::delete_source(app))
        .child(player::player(app))
        .child(toaster::host(app))
}

/// The app, or what comes before it while no playlist can be browsed.
fn content(app: &App) -> View {
    switch(
        with!([app] move || app.setup.open.get()),
        with!([app] move |setup, cx| match setup {
            true => welcome::screen(&app, cx),
            // It takes over from the setup softly, and is there at once otherwise.
            false => {
                let from = if app.setup.stage.get_untracked() == Stage::Ready { 0. } else { 1. };
                let part = follow(cx, from, Duration::from_millis(350), Ease::Out, || 1.);
                inside(&app).w_full().h_full().reactive_style(move || Styles::new().opacity(part.get()))
            }
        }),
    )
}

fn inside(app: &App) -> View {
    let main = column().h_full().flex_grow(1.).flex_basis(0.).min_w(0.).child(header(app)).child(
        switch(
            with!([app] move || app.route.get()),
            with!([app] move |route, cx| match route {
                Route::Home => home::screen(&app),
                Route::Source => source::screen(&app, cx),
                Route::Browse(kind) => browse::screen(&app, kind, cx),
                Route::Category { kind, id, name } => browse::category(&app, kind, id, name, cx),
                Route::Title(item) => title::screen(&app, item, cx),
                Route::Channel { item, category } => channel::screen(&app, item, category.map(|(id, _)| id), cx),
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
    let screens = row().w_full().flex_grow(1.).flex_basis(0.).min_h(0.).items_stretch().child(sidebar(app)).child(main);
    let strip = switch(with!([app] move || app.playback.fullscreen.get()), |fullscreen, _| match fullscreen {
        true => div(),
        false => div().w_full().h(TITLE_BAR).bg(rgb(SIDEBAR)).window_drag(),
    });
    column().items_stretch().child(strip.w_full().shrink_0()).child(screens)
}
