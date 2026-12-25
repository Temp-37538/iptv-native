//! The form that changes a source, and what it shares with the pages that
//! add one.
use crate::{
    app::{App, Peek},
    motion::opening,
    ui::{rgb, *},
    with,
};
use iptv_core::{Access, Source, SourceType};
use zgx::{compose::prelude::*, reactive::Signal};

/// A field under its name.
pub fn labelled(label: &str, input: View) -> View {
    column().w_full().gap(8.).items_stretch().child(text(label.to_owned()).text_size(14.).font_weight(500)).child(input)
}

/// A tall field with an icon. `with` completes the input itself.
pub fn icon_field(
    symbol: Icon,
    label: &str,
    placeholder: &str,
    value: Signal<String>,
    with: impl FnOnce(View) -> View,
) -> View {
    let input = text_input(label, value)
        .placeholder(placeholder)
        .placeholder_color(fade(MUTED, 0.8))
        .apply(bare_field)
        .text_size(14.);
    row()
        .w_full()
        .h(48.)
        .px(12.)
        .gap(12.)
        .items_center()
        .rounded(6.)
        .bg(fade(RAISED, 0.3))
        .border_1()
        .border_color(rgb(BORDER))
        .child(icon(symbol, 16., MUTED))
        .child(with(input))
}

/// Why the form was refused.
pub fn message(error: Signal<Option<String>>) -> View {
    switch_or_none(
        move || error.get(),
        |error, _| {
            error.map(|error| {
                row()
                    .w_full()
                    .px(16.)
                    .py(12.)
                    .rounded(8.)
                    .bg(rgb(CARD))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(text(error).text_color(rgb(DANGER)).text_wrap(true).flex_grow(1.).flex_basis(0.))
            })
        },
    )
    .w_full()
}

pub fn edit_source(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let open = cx.state(false);
        let effect = app.runtime.effect(with!([app, open] move || {
            open.set(app.editing.with(Option::is_some));
        }));
        cx.retain(effect);
        let close = with!([app] move || { app.editing.set(None); });
        let style = opening(cx, &open);
        modal("Source", open)
            .reactive_style(style)
            .on_dismiss(close)
            .w(502.)
            .p(0.)
            .bg(rgb(BACKGROUND))
            .rounded(12.)
            .border_1()
            .border_color(rgb(BORDER))
            .child(switch_or_none(
                with!([app] move || app.editing.get()),
                with!([app] move |source, cx| source.map(|source| content(&app, source, cx))),
            ))
    })
}

fn content(app: &App, source: Source, cx: &mut Context) -> View {
    let is_xtream = source.source_type == SourceType::Xtream;
    let name = cx.state(source.name.clone());
    let [server, username, password, address] = [(); 4].map(|()| cx.state(String::new()));
    let error = cx.state(None::<String>);
    let busy = cx.state(false);

    // The server and the username as they are, for only one to be typed again.
    // The password stays out of sight, as does an M3U address, which often
    // holds one.
    let current = cx.state((String::new(), String::new()));
    if is_xtream {
        let id = source.id;
        app.attempt(
            move |engine| engine.access(id),
            with!([server, username, current] move |_, access| {
                // Without its credentials, all is to be typed again.
                if let Ok(Access::Xtream { server: at, username: user, .. }) = access {
                    server.set(at.clone());
                    username.set(user.clone());
                    current.set((at, user));
                }
            }),
        );
    }

    let submit = with!([app, name, server, username, password, address, current, error, busy] move || {
        if busy.get_untracked() {
            return;
        }
        error.set(None);
        busy.set(true);
        let [name, server, username, password, address] =
            [&name, &server, &username, &password, &address].map(|field| field.with_untracked(|t| t.trim().to_owned()));
        let (before, current) = (source.clone(), current.get_untracked());
        // Only the name when nothing else changed.
        let account = (&server, &username) != (&current.0, &current.1) || !password.is_empty() || !address.is_empty();
        let work = move |engine: &iptv_core::Engine| {
            if !name.is_empty() && name != before.name {
                engine.rename_source(before.id, &name)?;
            }
            if account {
                match is_xtream {
                    true => engine.change_xtream(before.id, &server, &username, &password)?,
                    false => engine.change_m3u(before.id, &address)?,
                }
            }
            Ok((before.id, account))
        };
        let (error, busy) = (error.clone(), busy.clone());
        let saved = move |app: &App, result| {
            busy.set(false);
            match result {
                Ok((id, true)) => app.source_ready(id),
                Ok((_, false)) => {
                    app.refresh_sources();
                    app.editing.set(None);
                }
                Err(message) => {
                    error.set(Some(message));
                }
            }
        };
        if account { app.when(app.ask(work), saved) } else { app.attempt(work, saved) }
    });

    let half = |label: &str, input: View| labelled(label, input).flex_grow(1.).flex_basis(0.).min_w(0.);
    let fields = column().w_full().gap(16.).items_stretch();
    let fields = if is_xtream {
        fields
            .child(labelled(
                "Server URL",
                icon_field(Icon::Globe, "Server URL", "http://example.com:8080", server, |f| f),
            ))
            // Side by side: the whole form fits in the smallest window.
            .child(
                row()
                    .w_full()
                    .gap(16.)
                    .child(half("Username", icon_field(Icon::User, "Username", "Enter your username", username, |f| f)))
                    // A placeholder would show as dots, like a password.
                    .child(half(
                        "New password",
                        icon_field(Icon::Lock, "New password", "", password, |f| f.secure(true)),
                    )),
            )
    } else {
        fields.child(labelled(
            "New M3U URL",
            icon_field(Icon::Link, "New M3U URL", "http://example.com/playlist.m3u", address, |f| f),
        ))
    };
    let kept = if is_xtream { "password" } else { "URL" };
    let about = format!(
        "Leave the {kept} blank to keep the current one. Favorites, watch later, and viewing progress stay attached to this playlist."
    );
    let on_key = on_enter(submit.clone());
    column()
        .w(500.)
        .p(28.)
        .gap(18.)
        .items_stretch()
        .text_color(rgb(TEXT))
        .font_family(SANS)
        .text_size(14.)
        .on_event(on_key)
        .child(serif("Edit playlist", 32.).heading(2))
        .child(muted(about, 14.).text_wrap(true))
        .child(labelled(
            "Playlist name",
            icon_field(Icon::List, "Playlist name", "My Playlist", name, |f| focused(f, cx)),
        ))
        .child(fields)
        .child(message(error))
        .child(
            row()
                .pt(4.)
                .gap(10.)
                .justify_end()
                .child(quiet("Cancel").on_click(with!([app] move || { app.editing.set(None); })))
                .child(switch(with!([busy] move || busy.get()), move |busy, _| {
                    primary(if busy { "Checking..." } else { "Save changes" }).disabled(busy).on_click(submit.clone())
                })),
        )
}

/// Asks before a source goes, with all that was kept about it.
pub fn delete_source(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let open = cx.state(false);
        let effect = app.runtime.effect(with!([app, open] move || {
            open.set(app.deleting.with(Option::is_some));
        }));
        cx.retain(effect);
        let close = with!([app] move || { app.deleting.set(None); });
        let style = opening(cx, &open);
        modal("Delete playlist", open)
            .reactive_style(style)
            .on_dismiss(close.clone())
            .w(462.)
            .p(0.)
            .bg(rgb(BACKGROUND))
            .rounded(12.)
            .border_1()
            .border_color(rgb(BORDER))
            .child(switch_or_none(
                with!([app] move || app.deleting.get()),
                with!([app] move |source, _| {
                    let Source { id, name, .. } = source?;
                    let about = format!(
                        "Permanently deletes \"{name}\" along with its favorites, watch later, and viewing progress. Cannot be undone."
                    );
                    let delete = with!([app] move || {
                        app.deleting.set(None);
                        app.remove_source(id);
                    });
                    let buttons = row()
                        .pt(4.)
                        .gap(10.)
                        .justify_end()
                        .child(quiet("Cancel").on_click(close.clone()))
                        .child(danger("Delete").on_click(delete));
                    Some(
                        column()
                            .w(460.)
                            .p(28.)
                            .gap(18.)
                            .items_stretch()
                            .text_color(rgb(TEXT))
                            .font_family(SANS)
                            .text_size(14.)
                            .child(serif("Delete playlist?", 32.).heading(2))
                            .child(muted(about, 14.).line_height(20.).text_wrap(true))
                            .child(buttons),
                    )
                }),
            ))
    })
}
