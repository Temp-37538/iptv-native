//! Asks for the code of the adult lock, to put it or to take it off.
use super::form::{icon_field, labelled, message};
use crate::{
    app::{AdultCode, App, Peek},
    motion::opening,
    ui::{rgb, *},
    with,
};
use zgx::compose::prelude::*;

pub fn dialog(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let open = cx.state(false);
        let effect = app.runtime.effect(with!([app, open] move || {
            open.set(app.adult_code.with(Option::is_some));
        }));
        cx.retain(effect);
        let style = opening(cx, &open);
        modal("Adult lock", open)
            .reactive_style(style)
            .on_dismiss(with!([app] move || { app.adult_code.set(None); }))
            .w(462.)
            .p(0.)
            .bg(rgb(BACKGROUND))
            .rounded(12.)
            .border_1()
            .border_color(rgb(BORDER))
            .child(switch_or_none(
                with!([app] move || app.adult_code.get()),
                with!([app] move |asked, cx| asked.map(|asked| content(&app, asked, cx))),
            ))
    })
}

fn content(app: &App, asked: AdultCode, cx: &mut Context) -> View {
    let choosing = asked == AdultCode::Choose;
    let typed = cx.state(String::new());
    let error = cx.state(None::<String>);
    let submit = with!([app, typed, error] move || {
        error.set(None);
        let (code, error) = (typed.get_untracked(), error.clone());
        app.attempt(
            move |engine| if choosing { engine.lock_adult(&code) } else { engine.unlock_adult(&code) },
            move |app, answer| match answer {
                Ok(settings) => {
                    app.adult_code.set(None);
                    app.adult_lock_changed(settings);
                }
                Err(message) => {
                    error.set(Some(message));
                }
            },
        );
    });
    let (title, about, act) = match asked {
        AdultCode::Choose => ("Choose a code", "4 digits, asked for to turn the adult lock off.", "Turn on"),
        AdultCode::Enter => (
            "Turn off the adult lock",
            "Forgot the code? Type the password of one of your playlists instead, or its full M3U URL.",
            "Turn off",
        ),
    };
    // Shown while it is chosen: a mistake would lock its owner out.
    let field = icon_field(Icon::Lock, "Code", "", typed, |f| focused(f.secure(!choosing), cx));
    let buttons = row()
        .pt(4.)
        .gap(10.)
        .justify_end()
        .child(quiet("Cancel").on_click(with!([app] move || { app.adult_code.set(None); })))
        .child(primary(act).on_click(submit.clone()));
    column()
        .w(460.)
        .p(28.)
        .gap(18.)
        .items_stretch()
        .text_color(rgb(TEXT))
        .font_family(SANS)
        .text_size(14.)
        .on_event(on_enter(submit))
        .child(serif(title, 32.).heading(2))
        .child(muted(about, 14.).line_height(20.).text_wrap(true))
        .child(labelled("Code", field))
        .child(message(error))
        .child(buttons)
}
