//! The form that adds a source or changes its account.
use crate::{
    app::{App, Form, Peek},
    ui::{rgb, *},
    with,
};
use iptv_core::SourceType;
use zgx::compose::prelude::*;

pub fn modal_form(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let open = cx.state(false);
        let effect = app.runtime.effect(with!([app, open] move || {
            open.set(app.form.with(Option::is_some));
        }));
        cx.retain(effect);
        let close = with!([app] move || { app.form.set(None); });
        modal("Source", open)
            .on_dismiss(close)
            .w(462.)
            .p(0.)
            .bg(rgb(OVERLAY))
            .rounded(20.)
            .border_1()
            .border_color(rgb(BORDER))
            .child(switch_or_none(
                with!([app] move || app.form.get()),
                with!([app] move |form, cx| form.map(|form| content(&app, form, cx))),
            ))
    })
}

fn content(app: &App, form: Form, cx: &mut Context) -> View {
    let changed = match &form {
        Form::Add => None,
        Form::Change(source) => Some(source.clone()),
    };
    let xtream = cx.state(changed.as_ref().is_none_or(|source| source.source_type == SourceType::Xtream));
    let name = cx.state(changed.as_ref().map(|source| source.name.clone()).unwrap_or_default());
    let [server, username, password, address] = [(); 4].map(|()| cx.state(String::new()));
    let error = cx.state(None::<String>);
    let busy = cx.state(false);

    let submit = with!([app, xtream, name, server, username, password, address, error, busy, changed] move || {
        if busy.get_untracked() {
            return;
        }
        error.set(None);
        busy.set(true);
        let [name, server, username, password, address] =
            [&name, &server, &username, &password, &address].map(|field| field.with_untracked(|t| t.trim().to_owned()));
        let (is_xtream, before) = (xtream.get_untracked(), changed.clone());
        let work = move |engine: &iptv_core::Engine| {
            let Some(before) = before else {
                let added = match is_xtream {
                    true => engine.add_xtream(&name, &server, &username, &password),
                    false => engine.add_m3u(&name, &address),
                };
                return added.map(|source| (source.id, true));
            };
            if !name.is_empty() && name != before.name {
                engine.rename_source(before.id, &name)?;
            }
            // Only the name when nothing else is typed.
            let account = match is_xtream {
                true => !(server.is_empty() && username.is_empty() && password.is_empty()),
                false => !address.is_empty(),
            };
            if account {
                match is_xtream {
                    true => engine.change_xtream(before.id, &server, &username, &password)?,
                    false => engine.change_m3u(before.id, &address)?,
                }
            }
            Ok((before.id, account))
        };
        let (error, busy) = (error.clone(), busy.clone());
        app.attempt(work, move |app, result| {
            busy.set(false);
            match result {
                Ok((id, true)) => app.source_ready(id),
                Ok((_, false)) => {
                    app.refresh_sources();
                    app.form.set(None);
                }
                Err(message) => {
                    error.set(Some(message));
                }
            }
        });
    });

    let labelled = |label: &'static str, input: View| {
        column().w_full().gap(6.).items_stretch().child(muted(label, 12.)).child(input)
    };
    let adding = changed.is_none();
    let fields = switch(with!([xtream] move || xtream.get()), move |is_xtream, _| {
        let fields = column().w_full().gap(14.).items_stretch();
        if is_xtream {
            fields
                .child(labelled("Serveur", field("Serveur", "http://exemple.com:8080", server.clone())))
                .child(labelled("Identifiant", field("Identifiant", "", username.clone())))
                .child(labelled("Mot de passe", field("Mot de passe", "", password.clone()).secure(true)))
        } else {
            fields.child(labelled(
                "Adresse de la playlist",
                field("Adresse", "http://exemple.com/liste.m3u", address.clone()),
            ))
        }
    });
    let choose = |is_xtream: bool, label: &'static str| {
        pill(label, with!([xtream] move || xtream.get() == is_xtream)).on_click(with!([xtream] move || {
            xtream.set(is_xtream);
        }))
    };
    let hint = match adding {
        true => "Les identifiants sont gardés dans le coffre de Windows, jamais ailleurs.",
        false => "Laissez le compte vide pour ne changer que le nom.",
    };
    let on_key = on_enter(submit.clone());
    column()
        .w(460.)
        .p(28.)
        .gap(18.)
        .items_stretch()
        .text_color(rgb(TEXT))
        .font_family(SANS)
        .text_size(14.)
        .on_event(on_key)
        .child(serif(if adding { "Ajouter une source" } else { "Modifier la source" }, 32.).heading(2))
        .when(adding, |view| {
            view.child(row().gap(8.).child(choose(true, "Compte Xtream")).child(choose(false, "Adresse M3U")))
        })
        .child(labelled("Nom", focused(field("Nom", "Mon abonnement", name), cx)))
        .child(fields)
        .child(muted(hint, 12.).text_wrap(true))
        .child(switch_or_none(with!([error] move || error.get()), |error, _| {
            error.map(|error| {
                row()
                    .gap(10.)
                    .p(12.)
                    .rounded(10.)
                    .items_center()
                    .bg(fade(DANGER, 0.14))
                    .child(icon(Icon::Alert, 16., DANGER))
                    .child(text(error).text_size(13.).text_wrap(true).flex_grow(1.).flex_basis(0.))
            })
        }))
        .child(
            row()
                .pt(4.)
                .gap(10.)
                .justify_end()
                .child(secondary(None, "Annuler").on_click(with!([app] move || { app.form.set(None); })))
                .child(switch(with!([busy] move || busy.get()), move |busy, _| {
                    let label = match (busy, adding) {
                        (true, _) => "Vérification",
                        (false, true) => "Ajouter",
                        (false, false) => "Enregistrer",
                    };
                    primary(None, label).disabled(busy).on_click(submit.clone())
                })),
        )
}
