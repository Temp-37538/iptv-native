//! One field for the whole catalogue.
use super::cards::{channel, kind_name, open, tile_rows};
use crate::{
    app::{App, Peek},
    ui::{rgb, *},
    with,
};
use iptv_core::{Item, Kind};
use std::{rc::Rc, time::Duration};
use zgx::compose::prelude::*;

const LIMIT: u64 = 60;
const KINDS: [Kind; 3] = [Kind::Movie, Kind::Series, Kind::Live];

pub fn screen(app: &App, cx: &mut Context) -> View {
    // Searched once the typing pauses.
    let settled = cx.state(app.query.get_untracked());
    let tasks = cx.tasks();
    let first = std::cell::Cell::new(true);
    let effect = app.runtime.effect(with!([app, settled] move || {
        let typed = app.query.get();
        if !first.replace(false) {
            app.search_offset.set(0.);
        }
        let (query, settled) = (app.query.clone(), settled.clone());
        tasks.spawn(async move {
            zgx::timer::sleep(Duration::from_millis(140)).await;
            if query.with_untracked(|now| *now == typed) {
                settled.set(typed);
            }
        });
    }));
    cx.retain(effect);

    let found = app.watch(
        cx,
        with!([app, settled] move || {
            app.version.get();
            let (source, wanted, only) = (app.source.get(), settled.get(), app.query_kind.get());
            move |engine: &iptv_core::Engine| {
                let mut found: Vec<Vec<Item>> = Vec::new();
                for kind in KINDS {
                    let asked = only.is_none_or(|only| only == kind) && !wanted.trim().is_empty();
                    found.push(match source {
                        Some(source) if asked => engine.search(source, &wanted, &[kind], LIMIT)?,
                        _ => Vec::new(),
                    });
                }
                Ok(found)
            }
        }),
    );
    let choice = |kind: Option<Kind>, label: &'static str| {
        pill(label, with!([app] move || app.query_kind.get() == kind)).on_click(with!([app] move || {
            app.query_kind.set(kind);
        }))
    };
    let results =
        loaded(found, with!([app] move |found: Rc<Vec<Vec<Item>>>, _| results(&app, &found, &settled.get_untracked())));
    column()
        .w_full()
        .h_full()
        .items_stretch()
        .child(
            column()
                .px(40.)
                .pt(24.)
                .pb(20.)
                .gap(16.)
                .items_stretch()
                .child(serif("Recherche", 40.).heading(1))
                .child(field_with_focus(app, cx))
                .child(
                    row()
                        .gap(8.)
                        .child(choice(None, "Tout"))
                        .child(choice(Some(Kind::Movie), "Films"))
                        .child(choice(Some(Kind::Series), "Séries"))
                        .child(choice(Some(Kind::Live), "Chaînes")),
                ),
        )
        .child(page(app.search_offset.clone(), results))
}

fn field_with_focus(app: &App, cx: &mut Context) -> View {
    row()
        .w_full()
        .h(52.)
        .px(20.)
        .gap(14.)
        .items_center()
        .rounded(26.)
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .child(icon(Icon::Search, 19., MUTED))
        .child(
            text_input("Recherche", app.query.clone())
                .placeholder("Un film, une série, une chaîne")
                .placeholder_color(fade(MUTED, 0.7))
                .select_on_focus(true)
                .apply(bare_field)
                .text_size(17.)
                .apply(|field| focused(field, cx)),
        )
}

fn results(app: &App, found: &[Vec<Item>], wanted: &str) -> View {
    if wanted.trim().is_empty() {
        return empty(Icon::Search, "Que cherchez-vous ?", "Un titre, même incomplet ou sans accents.");
    }
    if found.iter().all(Vec::is_empty) {
        return empty(Icon::Search, "Aucun résultat", "Essayez avec moins de mots.");
    }
    let parts = KINDS.iter().zip(found).filter(|(_, items)| !items.is_empty()).map(|(kind, items)| {
        let more = if items.len() as u64 == LIMIT { "+" } else { "" };
        let title = row()
            .gap(10.)
            .items_center()
            .child(section(if *kind == Kind::Live { "Chaînes" } else { kind_name(*kind) }))
            .child(muted(format!("{}{more}", items.len()), 13.).pt(6.));
        let items: Vec<Rc<Item>> = items.iter().cloned().map(Rc::new).collect();
        column().w_full().gap(16.).items_stretch().child(title).child(match kind {
            Kind::Live => channels(app, &items),
            _ => tile_rows(app, *kind, items.into_iter().map(|item| (item, true)).collect::<Vec<_>>()),
        })
    });
    column().w_full().gap(32.).items_stretch().children(parts.collect::<Vec<_>>())
}

fn channels(app: &App, items: &[Rc<Item>]) -> View {
    column().w_full().items_stretch().children(
        items
            .iter()
            .map(|item| channel(app, item, with!([app, item] move || open(&app, &item))).hover(|s| s.bg(rgb(CARD))))
            .collect::<Vec<_>>(),
    )
}
