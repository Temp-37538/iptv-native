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
use zgx::{
    compose::prelude::*,
    reactive::Signal,
    scene::{BoxShadow, Transform},
    theme::mix,
};

pub fn title(kind: SourceType) -> &'static str {
    match kind {
        SourceType::Xtream => "Xtream Codes",
        SourceType::M3u => "Adresse M3U",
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
            "Avec l'adresse du serveur, l'identifiant et le mot de passe donnés par votre fournisseur.",
        ))
        .child(card(app, SourceType::M3u, Icon::File, "Avec le lien d'une playlist M3U donné par votre fournisseur."));
    let content = column()
        .items_center()
        .child(page_title("Ajouter une source").text_align(TextAlign::Center))
        .child(
            muted("Choisissez comment ajouter votre abonnement IPTV.", 16.)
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
                SourceType::Xtream => "Remplissez l'identifiant, le mot de passe et l'adresse du serveur.".into(),
                SourceType::M3u => "Remplissez l'adresse de la playlist.".into(),
            }));
            return;
        }
        busy.set(true);
        let (error, busy) = (error.clone(), busy.clone());
        app.attempt(
            move |engine| match kind {
                SourceType::Xtream => engine.add_xtream(&name, &server, &username, &password),
                SourceType::M3u => engine.add_m3u(&name, &address),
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
            "Connectez-vous avec l'adresse du serveur, l'identifiant et le mot de passe donnés par votre fournisseur. Ils sont gardés dans le coffre de Windows."
        }
        SourceType::M3u => {
            "Chaînes, films et séries d'un lien M3U, sans identifiant ni mot de passe. L'adresse est gardée dans le coffre de Windows."
        }
    };
    let fields = column().w_full().gap(20.).items_stretch();
    let fields = match kind {
        SourceType::Xtream => {
            let username =
                icon_field(Icon::User, "Identifiant", "Votre identifiant", typed.username, |f| focused(f, cx));
            fields
                .child(labelled("Identifiant", username))
                .child(labelled(
                    "Mot de passe",
                    icon_field(Icon::Lock, "Mot de passe", "", typed.password, |f| f.secure(true)),
                ))
                .child(labelled(
                    "Adresse du serveur",
                    icon_field(Icon::Globe, "Adresse du serveur", "http://exemple.com:8080", typed.server, |f| f),
                ))
        }
        SourceType::M3u => {
            let address =
                icon_field(Icon::Link, "Adresse M3U", "http://exemple.com/playlist.m3u", typed.address, |f| {
                    focused(f, cx)
                });
            fields.child(labelled("Adresse M3U", address))
        }
    };
    let name = labelled("Nom", icon_field(Icon::List, "Nom", "Ma playlist", typed.name, |f| f))
        .child(muted("Facultatif. Sans nom, celui du serveur est utilisé.", 14.).text_wrap(true));
    let back = plain("Ajouter une source")
        .gap(6.)
        .items_center()
        .text_color(rgb(MUTED))
        .hover(|s| s.text_color(rgb(TEXT)))
        .child(icon_plain(Icon::ArrowLeft, 14.))
        .child(text("Ajouter une source").text_size(14.).font_weight(500))
        .on_click(with!([app] move || app.go(Route::AddSource(None))));
    let on_key = on_enter(submit.clone());
    let send = switch(with!([busy] move || busy.get()), move |busy, _| {
        primary(None, if busy { "Vérification..." } else { "Ajouter la source" })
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
