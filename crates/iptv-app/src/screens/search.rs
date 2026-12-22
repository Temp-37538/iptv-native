//! One field for the whole catalogue.
use super::{
    cards::{kind_icon, kind_name, open},
    parts::page_header,
};
use crate::{
    app::{App, Peek},
    media::picture,
    ui::{rgb, *},
    with,
};
use iptv_core::{Item, Kind};
use std::{rc::Rc, time::Duration};
use zgx::compose::prelude::*;

const LIMIT: u64 = 60;
const KINDS: [Kind; 3] = [Kind::Live, Kind::Movie, Kind::Series];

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
    let about = with!([app] move || {
        let id = app.source.get();
        let name = app.sources.with(|all| all.iter().find(|s| Some(s.id) == id).map(|s| s.name.clone()));
        name.map_or_else(String::new, |name| format!("Chaînes, films et séries de {name}."))
    });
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
                .pb(24.)
                .gap(24.)
                .items_stretch()
                .child(page_header("Recherche", text_signal(about)))
                .child(field_with_focus(app, cx))
                .child(
                    row()
                        .gap(8.)
                        .child(choice(None, "Tout"))
                        .child(choice(Some(Kind::Live), "Chaînes"))
                        .child(choice(Some(Kind::Movie), "Films"))
                        .child(choice(Some(Kind::Series), "Séries")),
                ),
        )
        .child(page(app.search_offset.clone(), results))
}

fn field_with_focus(app: &App, cx: &mut Context) -> View {
    row()
        .w_full()
        .max_w(768.)
        .h(48.)
        .px(12.)
        .gap(12.)
        .items_center()
        .rounded(8.)
        .bg(rgb(BACKGROUND))
        .border_1()
        .border_color(rgb(BORDER))
        .child(icon(Icon::Search, 16., MUTED))
        .child(
            text_input("Recherche", app.query.clone())
                .placeholder("Chercher dans toute la source")
                .placeholder_color(fade(MUTED, 0.7))
                .select_on_focus(true)
                .apply(bare_field)
                .text_size(16.)
                .apply(|field| focused(field, cx)),
        )
}

fn results(app: &App, found: &[Vec<Item>], wanted: &str) -> View {
    if wanted.trim().is_empty() {
        return empty(Icon::Search, "Que cherchez-vous ?", "Un titre, même incomplet ou sans accents.");
    }
    if found.iter().all(Vec::is_empty) {
        return empty(Icon::Search, "Aucun résultat", "Essayez avec moins de mots, ou un autre type de contenu.");
    }
    let parts = KINDS.iter().zip(found).filter(|(_, items)| !items.is_empty()).map(|(kind, items)| {
        let more = if items.len() as u64 == LIMIT { "+" } else { "" };
        let title = row()
            .gap(8.)
            .items_center()
            .child(text(plural(*kind)).text_size(18.).font_weight(600).letter_spacing(-0.45).heading(2))
            .child(muted(format!("({}{more})", items.len()), 14.));
        let items: Vec<Rc<Item>> = items.iter().cloned().map(Rc::new).collect();
        let lines = items.chunks(2).map(|pair| {
            let missing = 2 - pair.len();
            row()
                .w_full()
                .gap(8.)
                .children(pair.iter().map(|item| result(app, item)).collect::<Vec<_>>())
                .children((0..missing).map(|_| div().flex_grow(1.).flex_basis(0.)).collect::<Vec<_>>())
        });
        let lines = column().w_full().gap(8.).items_stretch().children(lines.collect::<Vec<_>>());
        column().w_full().gap(12.).items_stretch().child(title).child(lines)
    });
    column().w_full().gap(32.).items_stretch().children(parts.collect::<Vec<_>>())
}

fn plural(kind: Kind) -> &'static str {
    if kind == Kind::Live { "Chaînes" } else { kind_name(kind) }
}

/// A title found: its image and its name.
fn result(app: &App, item: &Rc<Item>) -> View {
    let symbol = kind_icon(item.kind);
    let (fit, size) = match item.kind {
        Kind::Live => (ObjectFit::Contain, 48.),
        _ => (ObjectFit::Cover, 56.),
    };
    let thumbnail = row()
        .size(56., 56.)
        .shrink_0()
        .rounded(8.)
        .overflow_hidden()
        .items_center()
        .justify_center()
        .bg(rgb(RAISED))
        .child(picture(app, item.image.as_deref(), fit, (size, size), 0., move || {
            row().items_center().justify_center().child(icon(symbol, 24., FAINT))
        }));
    plain(item.name.clone())
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .p(12.)
        .gap(12.)
        .items_center()
        .justify_start()
        .rounded(12.)
        .bg(rgb(CARD))
        .border_1()
        .border_color(fade(BORDER, 0.5))
        .hover(|s| s.bg(rgb(RAISED)).border_color(fade(PRIMARY, 0.3)).text_color(rgb(PRIMARY)))
        .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
        .child(thumbnail)
        .child(
            text(item.name.clone()).text_size(14.).font_weight(500).truncate().flex_grow(1.).flex_basis(0.).min_w(0.),
        )
        .on_click(with!([app, item] move || open(&app, &item)))
}
