//! The window around the screens: what it holds and its keys.
use super::{browse, channel, form, header::header, home, player, saved, search, settings, sidebar::sidebar, title};
use crate::{
    app::{App, Form, Peek, Route},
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
    let watching = with!([app] move || app.player_covers());
    // Heard by the document: a key counts even with nothing focused.
    let keys = with!([app] move |event: &InputEvent| {
        // The player covers the screens and has its own shortcuts.
        if app.form.with_untracked(Option::is_some) || app.runtime.untracked(|| app.player_covers()) {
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
        .child(
            switch(
                with!([app] move || app.sources.with(Vec::is_empty)),
                with!([app] move |none, _| if none { welcome(&app) } else { inside(&app) }),
            )
            .w_full()
            .h_full()
            .reactive_style(move || match watching() {
                true => Styles::new().invisible(),
                false => Styles::new().visible(),
            }),
        )
        .child(form::modal_form(app))
        .child(player::player(app))
        .child(zgx_components::toast_host())
}

fn inside(app: &App) -> View {
    let main = column().h_full().flex_grow(1.).flex_basis(0.).min_w(0.).child(header(app)).child(
        switch(
            with!([app] move || app.route.get()),
            with!([app] move |route, cx| match route {
                Route::Home => home::screen(&app, cx),
                Route::Browse(kind) => browse::screen(&app, kind, cx),
                Route::Category { kind, id, name } => browse::category(&app, kind, id, name, cx),
                Route::Title(item) => title::screen(&app, item, cx),
                Route::Channel { item, category } => channel::screen(&app, item, category.map(|(id, _)| id), cx),
                Route::Search => search::screen(&app, cx),
                Route::Favorites => saved::screen(&app, true, cx),
                Route::WatchLater => saved::screen(&app, false, cx),
                Route::Settings => settings::screen(&app, cx),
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

/// Nothing yet: the first source to add.
fn welcome(app: &App) -> View {
    column().w_full().h_full().child(div().w_full().h(44.).window_drag()).child(
        column()
            .w_full()
            .flex_grow(1.)
            .items_center()
            .justify_center()
            .pb(60.)
            .gap(18.)
            .child(
                row()
                    .size(72., 72.)
                    .rounded(22.)
                    .bg(rgb(PRIMARY))
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::Tv, 34., ON_PRIMARY)),
            )
            .child(serif("Bienvenue", 52.).heading(1))
            .child(
                muted("Ajoutez votre abonnement pour retrouver vos chaînes, vos films et vos séries. Tout reste sur ce PC.", 15.)
                    .text_wrap(true)
                    .text_align(TextAlign::Center)
                    .max_w(440.)
                    .line_height(23.),
            )
            .child(primary(Some(Icon::Plus), "Ajouter une source").mt(8.).on_click(with!([app] move || {
                app.form.set(Some(Form::Add));
            }))),
    )
}
