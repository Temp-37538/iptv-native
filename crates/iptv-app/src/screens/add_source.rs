//! The pages that add a source: which kind, then its form.
use super::{
    cards::ZOOM,
    form::{icon_field, labelled, message},
    parts::page_title,
};
use crate::{
    app::{App, Peek, Route},
    motion::{Ease, watch_pointer, while_on},
    ui::{rgb, *},
    with,
};
use iptv_core::SourceType;
use std::ops::ControlFlow;
use zgx::{
    compose::prelude::*,
    reactive::Signal,
    scene::{BoxShadow, Transform},
    theme::mix,
};

pub fn title(kind: SourceType) -> &'static str {
    match kind {
        SourceType::Xtream => "Xtream Codes",
        SourceType::M3u => "M3U URL",
    }
}

pub fn screen(app: &App, kind: Option<SourceType>, cx: &mut Context) -> View {
    match kind {
        None => choice(app, cx),
        Some(kind) => form(app, kind, cx),
    }
}

fn choice(app: &App, cx: &mut Context) -> View {
    let cards = row()
        .w_full()
        .max_w(896.)
        .gap(24.)
        .items_stretch()
        .child(card(
            app,
            SourceType::Xtream,
            Icon::RadioTower,
            "Connect using Xtream Codes API credentials with server URL, username and password",
        ))
        .child(card(
            app,
            SourceType::M3u,
            Icon::File,
            "Import your playlist from an M3U URL link provided by your IPTV service",
        ));
    let content = column()
        .items_center()
        .child(page_title("Add playlist").text_align(TextAlign::Center))
        .child(
            muted("Choose how you want to add your IPTV playlist to get started", 16.)
                .text_align(TextAlign::Center)
                .pt(8.)
                .pb(32.),
        )
        .child(cards);
    let height = with!([app] move || Styles::new().min_h((app.viewport.get().1 * 0.8 - super::header::HEIGHT).max(0.)));
    page(cx.state(0.), content.justify_center().reactive_style(height))
}

fn card(app: &App, kind: SourceType, symbol: Icon, about: &str) -> View {
    let (app, about) = (app.clone(), about.to_owned());
    component(move |cx| {
        let over = cx.state(false);
        let part = while_on(cx, ZOOM, Ease::Out, &over);
        let mark = with!([part] move || {
            let part = part.get();
            Styles::new()
                .bg(mix(fade(PRIMARY, 0.1), rgb(PRIMARY), part))
                .text_color(mix(rgb(PRIMARY), rgb(ON_PRIMARY), part))
        });
        // It rises, with its shadow under it.
        let raised = move || {
            let part = part.get();
            Styles::new().border_color(mix(fade(TEXT, 0.1), fade(PRIMARY, 0.5), part)).translate(0., -4. * part).shadow(
                BoxShadow {
                    color: fade(SHADOW, 0.3 * part),
                    offset: Transform { x: 0., y: 8. },
                    blur_radius: 10.,
                    spread: -4.,
                },
            )
        };
        plain(title(kind))
            .flex_col()
            .flex_grow(1.)
            .flex_basis(0.)
            .min_w(0.)
            .p(24.)
            .items_center()
            .justify_start()
            .rounded(12.)
            .bg(rgb(CARD))
            .border_1()
            .reactive_style(raised)
            .hover(|s| s.bg(rgb(CARD)))
            .active(|s| s.bg(rgb(CARD)).scale(0.99))
            .focus(|s| s.stroke(2., rgb(PRIMARY), StrokeAlign::Outside))
            .child(
                row()
                    .size(64., 64.)
                    .mb(16.)
                    .rounded(32.)
                    .items_center()
                    .justify_center()
                    .reactive_style(mark)
                    .child(icon_plain(symbol, 32.)),
            )
            .child(text(title(kind)).text_size(20.).font_weight(500))
            .child(muted(about, 14.).pt(16.).line_height(22.75).text_wrap(true).text_align(TextAlign::Center))
            .on_event(watch_pointer(over))
            .on_click(move || app.go(Route::AddSource(Some(kind))))
    })
    .flex_grow(1.)
    .flex_basis(0.)
}

/// What is typed in the form.
#[derive(Clone)]
struct Typed {
    server: Signal<String>,
    username: Signal<String>,
    password: Signal<String>,
    address: Signal<String>,
    name: Signal<String>,
}

fn form(app: &App, kind: SourceType, cx: &mut Context) -> View {
    let empty = || cx.state(String::new());
    let typed = Typed { server: empty(), username: empty(), password: empty(), address: empty(), name: empty() };
    let error = cx.state(None::<String>);
    let busy = cx.state(false);
    let submit = with!([app, typed, error, busy] move || {
        if busy.get_untracked() {
            return;
        }
        error.set(None);
        let read = |field: &Signal<String>| field.with_untracked(|text| text.trim().to_owned());
        let (server, username, password) = (read(&typed.server), read(&typed.username), read(&typed.password));
        let (address, name) = (read(&typed.address), read(&typed.name));
        let missing = match kind {
            SourceType::Xtream => server.is_empty() || username.is_empty() || password.is_empty(),
            SourceType::M3u => address.is_empty(),
        };
        if missing {
            error.set(Some(match kind {
                SourceType::Xtream => "Fill in the username, the password and the server URL.".into(),
                SourceType::M3u => "M3U URL is required.".into(),
            }));
            return;
        }
        busy.set(true);
        let (error, busy) = (error.clone(), busy.clone());
        app.attempt(
            move |engine| match kind {
                SourceType::Xtream => engine.add_xtream(&name, &server, &username, &password),
                SourceType::M3u => engine.add_m3u(&name, &address, |_| ControlFlow::Continue(())),
            },
            move |app, added| {
                busy.set(false);
                match added {
                    Ok(source) => app.source_ready(source.id),
                    Err(message) => {
                        error.set(Some(message));
                    }
                }
            },
        );
    });

    let about = match kind {
        SourceType::Xtream => {
            "Connect with the server URL, username and password from your IPTV provider. They are kept in the Windows Credential Manager."
        }
        SourceType::M3u => {
            "Import live TV, movies, and series from an M3U link. Xtream username and password are not required. The URL is kept in the Windows Credential Manager."
        }
    };
    let fields = column().w_full().gap(20.).items_stretch();
    let fields = match kind {
        SourceType::Xtream => {
            let username =
                icon_field(Icon::User, "Username", "Enter your username", typed.username, |f| focused(f, cx));
            fields
                .child(labelled("Username", username))
                .child(labelled("Password", icon_field(Icon::Lock, "Password", "", typed.password, |f| f.secure(true))))
                .child(labelled(
                    "Server URL",
                    icon_field(Icon::Globe, "Server URL", "http://example.com:8080", typed.server, |f| f),
                ))
        }
        SourceType::M3u => {
            let address =
                icon_field(Icon::Link, "M3U URL", "http://example.com/playlist.m3u", typed.address, |f| focused(f, cx));
            fields.child(labelled("M3U URL", address))
        }
    };
    let name = labelled("Playlist name", icon_field(Icon::List, "Playlist name", "My Playlist", typed.name, |f| f))
        .child(muted("Optional. If you leave it blank, the host name is used.", 14.).text_wrap(true));
    let back = plain("Add playlist")
        .gap(6.)
        .items_center()
        .text_color(rgb(MUTED))
        .hover(|s| s.text_color(rgb(TEXT)))
        .child(icon_plain(Icon::ArrowLeft, 14.))
        .child(text("Add playlist").text_size(14.).font_weight(500))
        .on_click(with!([app] move || app.go(Route::AddSource(None))));
    let on_key = on_enter(submit.clone());
    let send = switch(with!([busy] move || busy.get()), move |busy, _| {
        primary(None, if busy { "Checking..." } else { "Add playlist" })
            .w_full()
            .h(48.)
            .rounded(6.)
            .disabled(busy)
            .on_click(submit.clone())
    });
    let content = column()
        .w_full()
        .max_w(448.)
        .items_stretch()
        .child(row().child(back))
        .child(page_title(title(kind)).pt(16.))
        .child(muted(about, 14.).pt(8.).line_height(20.).text_wrap(true))
        .child(fields.pt(32.).child(name).child(send.w_full().pt(8.)).child(message(error)).on_event(on_key));
    page(cx.state(0.), column().items_start().child(content))
}
