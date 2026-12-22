//! Films and series: the categories on the left, the posters on the right.
use super::{
    cards::{kind_icon, kind_name, poster_grid},
    shell::{MARGINS, SIDEBAR_WIDTH},
};
use crate::{
    app::{App, Peek, Shelf},
    ui::{rgb, *},
    with,
};
use iptv_core::{Category, Kind, Sort};
use std::rc::Rc;
use zgx::{
    compose::prelude::*,
    input::{EventContext, InputEvent},
};
use zgx_components::{SelectOption, select};

pub const CATEGORIES_WIDTH: f32 = 250.;
const CATEGORY_ROW: f32 = 38.;

pub fn screen(app: &App, kind: Kind, cx: &mut Context) -> View {
    let shelf = app.shelf(kind);
    app.more(&shelf);
    let width = with!([app] move || app.viewport.get().0 - SIDEBAR_WIDTH - CATEGORIES_WIDTH - MARGINS - 28.);
    let grid = switch(
        with!([shelf] move || (shelf.loaded.get(), shelf.error.get(), shelf.items.with(Vec::is_empty))),
        with!([app, shelf] move |(loaded, error, none), _| match (loaded, error, none) {
            (false, ..) => waiting(),
            (true, Some(error), true) => empty(Icon::Alert, "Ça n'a pas marché", &error),
            (true, None, true) => nothing(&app, kind),
            _ => {
                let more = with!([app, shelf] move || app.more(&shelf));
                poster_grid(&app, shelf.items.clone(), shelf.offset.clone(), width.clone(), more)
            }
        }),
    )
    .flex_col()
    .items_stretch()
    .w_full()
    .flex_grow(1.)
    .flex_basis(0.);
    row().w_full().h_full().pl(24.).pr(24.).gap(28.).items_stretch().child(categories(app, &shelf, cx)).child(
        column()
            .flex_grow(1.)
            .flex_basis(0.)
            .min_w(0.)
            .gap(18.)
            .items_stretch()
            .child(header(app, &shelf, cx))
            .child(grid),
    )
}

pub fn nothing(app: &App, kind: Kind) -> View {
    if app.syncing.with_untracked(Option::is_some) {
        return empty(kind_icon(kind), "Le catalogue arrive", "Il se télécharge, cela prend quelques secondes.");
    }
    empty(kind_icon(kind), "Rien ici", "Cette partie du catalogue est vide chez votre fournisseur.")
}

fn sort_value(sort: Sort) -> &'static str {
    match sort {
        Sort::Provider => "provider",
        Sort::Name => "name",
        Sort::Recent => "recent",
        Sort::Rating => "rating",
    }
}

/// The name of the category and the order.
pub fn header(app: &App, shelf: &Shelf, cx: &mut Context) -> View {
    let names = app.watch(
        cx,
        with!([app, shelf] move || {
            app.version.get();
            let (source, kind) = (app.source.get(), shelf.kind);
            move |engine: &iptv_core::Engine| source.map_or(Ok(Vec::new()), |id| engine.categories(id, kind))
        }),
    );
    let title = with!([shelf] move || {
        let chosen = shelf.category.get();
        let name = chosen.and_then(|chosen| match names.get() {
            crate::app::Load::Ready(all) => all.iter().find(|category| category.id == chosen).map(|c| c.name.clone()),
            _ => None,
        });
        name.unwrap_or_else(|| kind_name(shelf.kind).to_owned())
    });
    let sort = cx.state(sort_value(shelf.sort.get_untracked()).to_owned());
    let effect = app.runtime.effect(with!([app, shelf, sort] move || {
        let chosen = sort.get();
        let all = [Sort::Provider, Sort::Name, Sort::Recent, Sort::Rating];
        if let Some(sort) = all.into_iter().find(|sort| sort_value(*sort) == chosen) {
            app.choose_sort(&shelf, sort);
        }
    }));
    cx.retain(effect);
    let mut options =
        vec![SelectOption::new("provider", "Ordre du fournisseur"), SelectOption::new("name", "De A à Z")];
    if shelf.kind != Kind::Live {
        options.push(SelectOption::new("recent", "Ajouts récents"));
        options.push(SelectOption::new("rating", "Mieux notés"));
    }
    row()
        .w_full()
        .h(48.)
        .gap(16.)
        .items_center()
        .child(
            text_signal(title)
                .font_family(SERIF)
                .text_size(36.)
                .line_height(44.)
                .heading(1)
                .truncate()
                .flex_grow(1.)
                .flex_basis(0.),
        )
        .child(select("Trier", sort, options, "Trier").w(196.).h(36.).rounded(18.).shrink_0())
}

/// The categories, those pinned first, with a field to find one.
pub fn categories(app: &App, shelf: &Shelf, cx: &mut Context) -> View {
    let all = app.watch(
        cx,
        with!([app, shelf] move || {
            app.version.get();
            let (source, kind) = (app.source.get(), shelf.kind);
            move |engine: &iptv_core::Engine| source.map_or(Ok(Vec::new()), |id| engine.categories(id, kind))
        }),
    );
    // Kept while the answer to a change comes: the list does not blink.
    let shown = cx.state(Vec::<Rc<Category>>::new());
    let effect = app.runtime.effect(with!([shelf, shown] move || {
        let wanted = shelf.filter.with(|text| text.trim().to_lowercase());
        if let crate::app::Load::Ready(all) = all.get() {
            let matching = all.iter().filter(|category| category.name.to_lowercase().contains(&wanted));
            shown.set(matching.cloned().map(Rc::new).collect());
        }
    }));
    cx.retain(effect);

    let everything = line(
        with!([shelf] move || shelf.category.with(Option::is_none)),
        &format!("{} : tout", kind_name(shelf.kind)),
        None,
        None,
    )
    .on_click(with!([app, shelf] move || app.choose_category(&shelf, None)));
    let list = virtual_list(
        shelf.categories_offset.clone(),
        CATEGORY_ROW,
        6,
        with!([shown] move || shown.with(Vec::len)),
        with!([shown] move |at| {
            shown.with(|all| (all[at].id.clone(), all[at].pinned, all[at].count, all[at].name.clone()))
        }),
        with!([app, shelf] move |_, (id, pinned, count, name): (String, bool, u64, String), cx| {
            category(&app, &shelf, id, pinned, count, name, cx)
        }),
    )
    .scrollbar_style(thin_bar())
    .w_full()
    .flex_grow(1.)
    .flex_basis(0.);
    column()
        .w(CATEGORIES_WIDTH)
        .shrink_0()
        .h_full()
        .gap(6.)
        .pb(12.)
        .items_stretch()
        .child(search_field("Chercher une catégorie", shelf.filter.clone(), 40.).mb(6.))
        .child(everything)
        .child(list)
}

fn line(lit: impl Fn() -> bool + 'static, name: &str, count: Option<u64>, end: Option<View>) -> View {
    row()
        .w_full()
        .h(36.)
        .pl(12.)
        .pr(6.)
        .gap(8.)
        .items_center()
        .rounded(9.)
        .cursor(Cursor::Pointer)
        .role(zgx::semantics::Role::Button)
        .accessible_label(name.to_owned())
        .reactive_style(move || match lit() {
            true => Styles::new().bg(fade(PRIMARY, 0.14)).text_color(rgb(PRIMARY)),
            false => Styles::new().text_color(rgb(TEXT)),
        })
        .hover(|s| s.bg(rgb(RAISED)))
        .child(text(name.to_owned()).text_size(13.).truncate().flex_grow(1.).flex_basis(0.))
        .when_some(count, |view, count| view.child(muted(thousands(count), 12.).pr(6.)))
        .when_some(end, |view, end| view.child(end))
}

fn category(app: &App, shelf: &Shelf, id: String, pinned: bool, count: u64, name: String, cx: &mut Context) -> View {
    let over = cx.state(false);
    let kind = shelf.kind;
    let change = |pin: bool| {
        with!([app, id] move || {
            let Some(source) = app.source.get_untracked() else { return };
            let id = id.clone();
            app.act(
                move |engine| match pin {
                    true => engine.pin_category(source, kind, &id, !pinned),
                    false => engine.hide_category(source, kind, &id, true),
                },
                // A hidden category's titles leave the list, a pinned one only moves.
                move |app, ()| if pin { app.progress_changed() } else { app.reload() },
            );
        })
    };
    let (pin, hide) = (change(true), change(false));
    // Hiding the category being shown would leave its titles on screen.
    let hide = with!([app, shelf, id] move || {
        if shelf.category.with_untracked(|chosen| chosen.as_ref() == Some(&id)) {
            app.choose_category(&shelf, None);
        }
        hide();
        app.tell("Catégorie masquée. Elle se réaffiche dans les réglages.");
    });
    let buttons = switch_or_none(with!([over] move || over.get()), move |over, _| {
        let small = |symbol, label: &'static str| icon_button(symbol, label).size(26., 26.);
        match (over, pinned) {
            (true, _) => Some(
                row()
                    .shrink_0()
                    .child(small(Icon::Pin, if pinned { "Détacher" } else { "Épingler en haut" }).on_click(pin.clone()))
                    .child(small(Icon::EyeOff, "Masquer").on_click(hide.clone())),
            ),
            (false, true) => Some(icon(Icon::Pin, 13., PRIMARY).mr(6.)),
            (false, false) => None,
        }
    });
    line(
        with!([shelf, id] move || shelf.category.with(|chosen| chosen.as_ref() == Some(&id))),
        &name,
        Some(count),
        Some(buttons),
    )
    .on_event(move |event: &mut EventContext| match event.event {
        InputEvent::PointerEnter => {
            over.set(true);
        }
        InputEvent::PointerLeave => {
            over.set(false);
        }
        _ => {}
    })
    .on_click(with!([app, shelf] move || app.choose_category(&shelf, Some(id.clone()))))
}
