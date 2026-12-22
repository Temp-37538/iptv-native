//! The sources, playback, the adult lock and the hidden categories.
use super::{cards::kind_name, home::subscription};
use crate::{
    app::{App, Form, Peek},
    clock,
    ui::{rgb, *},
    with,
};
use iptv_core::{Category, Kind, Source, SourceType, Theme};
use std::{rc::Rc, time::Duration};
use zgx::{compose::prelude::*, reactive::Signal};

pub fn screen(app: &App, cx: &mut Context) -> View {
    let sources = keyed(
        with!([app] move || app.sources.with(|all| all.iter().cloned().map(ById).collect())),
        with!([app] move |ById(source), cx| source_card(&app, source, cx)),
    )
    .flex_col()
    .w_full()
    .gap(12.)
    .items_stretch();
    let add = primary(Some(Icon::Plus), "Ajouter une source").on_click(with!([app] move || {
        app.form.set(Some(Form::Add));
    }));
    let content = column()
        .max_w(820.)
        .gap(40.)
        .items_stretch()
        .child(serif("Réglages", 40.).heading(1))
        .child(part("Apparence", appearance(app)))
        .child(part("Sources", column().w_full().gap(16.).items_stretch().child(sources).child(row().child(add))))
        .child(part("Lecture", playback(app, cx)))
        .child(part("Contenu", hidden(app, cx)));
    page(cx.state(0.), content)
}

/// A source as a key, whole: a new name or date makes a new card.
#[derive(Clone, PartialEq, Eq)]
struct ById(Source);
impl std::hash::Hash for ById {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.id.hash(state);
    }
}

fn part(title: &str, content: View) -> View {
    column().w_full().gap(16.).items_stretch().child(section(title)).child(content)
}

fn block() -> View {
    column().w_full().p(20.).gap(16.).items_stretch().rounded(16.).bg(rgb(CARD)).border_1().border_color(rgb(BORDER))
}

fn source_card(app: &App, source: Source, cx: &mut Context) -> View {
    let id = source.id;
    let account = app.watch(cx, move || move |engine: &iptv_core::Engine| engine.account(id));
    let kind = if source.source_type == SourceType::Xtream { "Compte Xtream" } else { "Playlist M3U" };
    let synced = match source.synced_at.and_then(clock::date) {
        Some(day) => format!("catalogue du {day} à {}", clock::hour(source.synced_at.unwrap_or_default())),
        None => "catalogue pas encore téléchargé".into(),
    };
    let status = text_signal(move || match account.get() {
        crate::app::Load::Ready(account) => match account.as_ref() {
            Some(account) => {
                let limit = account.max_connections.map(|most| match most {
                    1 => " · 1 écran à la fois".to_owned(),
                    _ => format!(" · {most} écrans à la fois"),
                });
                format!("{}{}", subscription(account), limit.unwrap_or_default())
            }
            None => String::new(),
        },
        crate::app::Load::Wait => "Vérification du compte".into(),
        crate::app::Load::Failed(error) => error,
    });
    // Asked twice: the favourites and the progress go too.
    let sure = cx.state(false);
    let remove = switch(
        with!([sure] move || sure.get()),
        with!([app, sure] move |asked, _| match asked {
            false => icon_button(Icon::Trash, "Supprimer").on_click(with!([sure] move || { sure.set(true); })),
            true => row()
                .gap(8.)
                .child(secondary(None, "Garder").h(34.).on_click(with!([sure] move || { sure.set(false); })))
                .child(danger("Supprimer, favoris compris").h(34.).on_click(with!([app] move || app.remove_source(id)))),
        }),
    );
    block().p(18.).child(
        row()
            .w_full()
            .gap(14.)
            .items_center()
            .child(
                column()
                    .flex_grow(1.)
                    .flex_basis(0.)
                    .min_w(0.)
                    .gap(4.)
                    .items_stretch()
                    .child(text(source.name.clone()).font_weight(600).text_size(15.).truncate())
                    .child(muted(format!("{kind} · {synced}"), 13.).text_wrap(true))
                    .child(status.text_size(13.).text_color(rgb(MUTED)).text_wrap(true)),
            )
            .child(
                row()
                    .gap(2.)
                    .items_center()
                    .shrink_0()
                    .child(
                        icon_button(Icon::Refresh, "Mettre à jour le catalogue")
                            .on_click(with!([app] move || app.sync(id))),
                    )
                    .child(icon_button(Icon::Pencil, "Modifier").on_click(with!([app, source] move || {
                        app.form.set(Some(Form::Change(source.clone())));
                    })))
                    .child(remove),
            ),
    )
}

/// A switch with what it does.
fn toggle(title: &str, about: &str, on: Signal<bool>) -> View {
    let state = on.clone();
    row()
        .w_full()
        .gap(24.)
        .items_center()
        .child(
            column()
                .flex_grow(1.)
                .flex_basis(0.)
                .gap(3.)
                .child(text(title.to_owned()).font_weight(500))
                .child(muted(about, 13.).text_wrap(true)),
        )
        .child(
            plain(title.to_owned())
                .role(zgx::semantics::Role::Switch)
                .w(44.)
                .h(26.)
                .p(3.)
                .rounded(13.)
                .shrink_0()
                .items_center()
                .reactive_style(move || match state.get() {
                    true => Styles::new().bg(rgb(PRIMARY)).justify_end(),
                    false => Styles::new().bg(rgb(SWITCH_OFF)).justify_start(),
                })
                .child(div().size(20., 20.).rounded(10.).bg(rgb(KNOB)))
                .on_click(with!([on] move || { on.update(|on| *on = !*on); })),
        )
}

fn appearance(app: &App) -> View {
    let choice = |label: &str, theme: Theme| {
        pill(label, with!([app] move || app.settings.with(|settings| settings.theme == theme)))
            .on_click(with!([app] move || app.change_settings(move |settings| settings.theme = theme, false)))
    };
    block().child(
        row()
            .w_full()
            .gap(8.)
            .items_center()
            .child(text("Thème").font_weight(500).flex_grow(1.).flex_basis(0.))
            .child(choice("Sombre", Theme::Dark))
            .child(choice("Clair", Theme::Light)),
    )
}

fn playback(app: &App, cx: &mut Context) -> View {
    let now = app.settings.get_untracked();
    let volume = cx.state(now.volume as f32);
    let auto_next = cx.state(now.auto_next);
    let tasks = cx.tasks();
    let effect = app.runtime.effect(with!([app, volume, auto_next] move || {
        let (level, next) = (volume.get(), auto_next.get());
        // Saved once the slider rests.
        let (app, volume) = (app.clone(), volume.clone());
        tasks.spawn(async move {
            zgx::timer::sleep(Duration::from_millis(250)).await;
            let same = app.settings.with_untracked(|s| s.volume as f32 == level && s.auto_next == next);
            if volume.get_untracked() == level && !same {
                app.change_settings(move |s| (s.volume, s.auto_next) = (level.round().into(), next), false);
            }
        });
    }));
    cx.retain(effect);
    block()
        .child(
            row()
                .w_full()
                .gap(24.)
                .items_center()
                .child(text("Volume au démarrage").font_weight(500).flex_grow(1.).flex_basis(0.))
                .child(slider("Volume", volume.clone(), 0. ..=100.).w(220.))
                .child(text_signal(move || format!("{:.0} %", volume.get())).text_color(rgb(MUTED)).w(48.)),
        )
        .child(toggle("Enchaîner les épisodes", "L'épisode suivant démarre à la fin du précédent.", auto_next))
}

fn hidden(app: &App, cx: &mut Context) -> View {
    let lock = cx.state(app.settings.with_untracked(|settings| settings.adult_lock));
    let effect = app.runtime.effect(with!([app, lock] move || {
        let on = lock.get();
        if app.settings.with_untracked(|settings| settings.adult_lock) != on {
            app.change_settings(move |settings| settings.adult_lock = on, true);
        }
    }));
    cx.retain(effect);
    let list = app.watch(cx, with!([app] move || {
        app.version.get();
        let source = app.source.get();
        move |engine: &iptv_core::Engine| {
            let mut all = Vec::new();
            if let Some(source) = source {
                for kind in [Kind::Live, Kind::Movie, Kind::Series] {
                    all.extend(engine.hidden_categories(source, kind)?.into_iter().map(|category| (kind, category)));
                }
            }
            Ok(all)
        }
    }));
    let lines = loaded(
        list,
        with!([app] move |list: Rc<Vec<(Kind, Category)>>, _| {
            if list.is_empty() {
                return muted("Aucune catégorie masquée.", 13.);
            }
            column().w_full().gap(4.).items_stretch().children(
                list.iter()
                    .map(|(kind, category)| {
                        let (kind, id) = (*kind, category.id.clone());
                        let show = with!([app] move || {
                            let Some(source) = app.source.get_untracked() else { return };
                            let id = id.clone();
                            app.act(move |engine| engine.hide_category(source, kind, &id, false), |app, ()| app.reload());
                        });
                        row()
                            .w_full()
                            .gap(12.)
                            .items_center()
                            .child(text(category.name.clone()).truncate().flex_grow(1.).flex_basis(0.))
                            .child(muted(kind_name(kind), 12.))
                            .child(secondary(None, "Réafficher").h(32.).on_click(show))
                    })
                    .collect::<Vec<_>>(),
            )
        }),
    );
    block()
        .child(toggle("Verrou adulte", "Retire les catégories pour adultes de partout, recherche comprise.", lock))
        .child(div().w_full().h(1.).bg(rgb(BORDER)))
        .child(text("Catégories masquées").font_weight(500))
        .child(lines)
}
