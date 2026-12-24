//! Le moteur IPTV dans un terminal : ajouter une source, chercher, lire.
//!
//! Sans argument, attend des commandes ; avec, exécute celle qu'ils forment.
mod console;

use console::{ask, ask_secret, clean};
use iptv_core::{
    Continue, Engine, Error, Item, ItemQuery, Kind, Resume, Series, Sort, SourceType, Step, Target,
    http::HttpOptions,
    playback::{Subscription, subscription},
    progress::episode_label,
    time::{now_ms, timestamp},
    vault::Vault,
};
use iptv_player::{Notice, Output};
use std::{
    ops::ControlFlow,
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

const HELP: &str = "\
  ajouter               ajouter un compte Xtream ou une adresse M3U
  sources               les sources ; « source 2 » pour en changer
  supprimer 2           oublier une source, ses favoris et sa progression
  synchro               télécharger le catalogue
  compte                état de l'abonnement
  direct, films, series les catégories
  ouvrir 3              ouvrir la catégorie, le film ou la série n° 3
  suite                 la page suivante de la catégorie
  chercher spider man   chercher dans tout le catalogue
  lire 3                lire la chaîne, le film ou l'épisode n° 3
  guide 3               le programme de la chaîne n° 3
  reprendre             les titres commencés
  favori 3, favoris     ajouter ou retirer, puis lister
  adulte                activer ou couper le verrou adulte
  quitter";

const PAGE: u64 = 30;

#[derive(Clone)]
enum Entry {
    Category { kind: Kind, id: String },
    Item(Item),
    Episode { source_id: i64, name: String, target: Target },
}

/// What the numbers of the last list stand for.
#[derive(Default)]
struct Session {
    source: Option<i64>,
    entries: Vec<Entry>,
    /// The category shown and how far.
    page: Option<(Kind, String, u64)>,
}

type Outcome = Result<(), String>;

fn say(error: Error) -> String {
    error.to_string()
}

fn main() -> ExitCode {
    let engine = match open() {
        Ok(engine) => engine,
        Err(error) => {
            eprintln!("{error}");
            console::wait_if_double_clicked();
            return ExitCode::FAILURE;
        }
    };
    let mut session =
        Session { source: engine.sources().ok().and_then(|all| Some(all.first()?.id)), ..Default::default() };
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if !arguments.is_empty() {
        return match session.run(&engine, &arguments.join(" ")) {
            Ok(_) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    println!("Moteur IPTV. « aide » pour les commandes.");
    if session.source.is_none() {
        println!("Aucune source : commence par « ajouter ».");
    }
    while let Some(line) = ask("> ") {
        match session.run(&engine, &line) {
            Ok(true) => {}
            Ok(false) => break,
            Err(error) => println!("{error}"),
        }
    }
    ExitCode::SUCCESS
}

fn open() -> Result<Engine, String> {
    let folder = data_folder().ok_or("Dossier de données introuvable")?;
    std::fs::create_dir_all(&folder).map_err(|error| format!("{} : {error}", folder.display()))?;
    Engine::open(folder.join("iptv.db"), vault(), HttpOptions::default()).map_err(say)
}

fn data_folder() -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os("IPTV_DOSSIER") {
        return Some(folder.into());
    }
    if cfg!(windows) {
        return Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("iptv-native"));
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share/iptv-native"))
}

#[cfg(windows)]
fn vault() -> Arc<dyn Vault> {
    Arc::new(iptv_core::vault::SystemVault::new("iptv-native"))
}

/// Only Windows is supported for now: elsewhere the accounts are forgotten
/// when the program ends.
#[cfg(not(windows))]
fn vault() -> Arc<dyn Vault> {
    Arc::new(iptv_core::vault::MemoryVault::default())
}

impl Session {
    /// False to stop.
    fn run(&mut self, engine: &Engine, line: &str) -> Result<bool, String> {
        let (command, rest) = line.trim().split_once(char::is_whitespace).unwrap_or((line.trim(), ""));
        let rest = rest.trim();
        match command.to_lowercase().as_str() {
            "" => {}
            "aide" | "help" | "?" => println!("{HELP}"),
            "quitter" | "exit" | "q" => return Ok(false),
            "ajouter" => self.add(engine)?,
            "sources" => self.sources(engine)?,
            "source" => {
                self.source = Some(nth_source(engine, rest)?);
                self.sources(engine)?;
            }
            "supprimer" => self.remove(engine, rest)?,
            "synchro" => sync(engine, self.current()?)?,
            "compte" => account(engine, self.current()?)?,
            "direct" => self.categories(engine, Kind::Live)?,
            "films" => self.categories(engine, Kind::Movie)?,
            "series" | "séries" => self.categories(engine, Kind::Series)?,
            "ouvrir" => self.open(engine, rest)?,
            "suite" => self.next_page(engine)?,
            "chercher" => self.search(engine, rest)?,
            "lire" => self.play(engine, rest)?,
            "guide" => self.guide(engine, rest)?,
            "reprendre" => self.resume(engine)?,
            "favori" => self.favorite(engine, rest)?,
            "favoris" => {
                let items = engine.favorites().map_err(say)?;
                self.show_items(items.into_iter().map(|entry| entry.item).collect());
            }
            "adulte" => {
                let settings = if !engine.settings().map_err(say)?.adult_lock {
                    let code = ask_secret("Choisis un code à 4 chiffres (rien ne s'affiche) : ");
                    engine.lock_adult(&code.ok_or("Abandonné.")?)
                } else if engine.adult_lock_has_code().map_err(say)? {
                    let code = ask_secret("Code, ou mot de passe d'une playlist (rien ne s'affiche) : ");
                    engine.unlock_adult(&code.ok_or("Abandonné.")?)
                } else {
                    engine.unlock_adult("")
                }
                .map_err(say)?;
                println!("Verrou adulte {}.", if settings.adult_lock { "activé" } else { "coupé" });
            }
            other => return Err(format!("Commande inconnue : {}. « aide » pour la liste.", clean(other))),
        }
        Ok(true)
    }

    fn current(&self) -> Result<i64, String> {
        self.source.ok_or_else(|| "Aucune source : commence par « ajouter ».".into())
    }

    fn entry(&self, number: &str) -> Result<Entry, String> {
        let at: usize = number.parse().map_err(|_| "Il faut un numéro de la dernière liste.")?;
        self.entries
            .get(at.wrapping_sub(1))
            .cloned()
            .ok_or_else(|| "Ce numéro n'est pas dans la dernière liste.".into())
    }

    fn add(&mut self, engine: &Engine) -> Outcome {
        let ended = || "Ajout abandonné.".to_string();
        let kind = ask("Type (1 : compte Xtream, 2 : adresse M3U) : ").ok_or_else(ended)?;
        let name = ask("Nom à afficher (facultatif) : ").ok_or_else(ended)?;
        let source = match kind.trim() {
            "1" => {
                let server = ask("Serveur (http://exemple:8080) : ").ok_or_else(ended)?;
                let username = ask("Identifiant : ").ok_or_else(ended)?;
                let password = ask_secret("Mot de passe (rien ne s'affiche) : ").ok_or_else(ended)?;
                println!("Vérification du compte...");
                engine.add_xtream(&name, &server, &username, &password)
            }
            "2" => {
                let address = ask_secret("Adresse M3U (rien ne s'affiche) : ").ok_or_else(ended)?;
                println!("Vérification de l'adresse...");
                engine.add_m3u(&name, &address, |_| ControlFlow::Continue(()))
            }
            _ => return Err("Réponds 1 ou 2.".into()),
        }
        .map_err(say)?;
        println!("« {} » est ajoutée.", clean(&source.name));
        self.source = Some(source.id);
        sync(engine, source.id)
    }

    fn sources(&self, engine: &Engine) -> Outcome {
        for (at, source) in engine.sources().map_err(say)?.iter().enumerate() {
            let mark = if Some(source.id) == self.source { '*' } else { ' ' };
            let kind = if source.source_type == SourceType::M3u { "M3U" } else { "Xtream" };
            let state = if engine.needs_sync(source.id).map_err(say)? { "à synchroniser" } else { "à jour" };
            println!("{mark}{:3}. {} ({kind}, {state})", at + 1, clean(&source.name));
        }
        Ok(())
    }

    fn remove(&mut self, engine: &Engine, number: &str) -> Outcome {
        let id = nth_source(engine, number)?;
        let sure = ask("Ses favoris et sa progression seront perdus. Tape « oui » pour confirmer : ");
        if sure.is_none_or(|answer| answer.trim().to_lowercase() != "oui") {
            return Err("Rien n'est supprimé.".into());
        }
        engine.remove_source(id).map_err(say)?;
        *self =
            Session { source: engine.sources().map_err(say)?.first().map(|source| source.id), ..Default::default() };
        println!("Source supprimée.");
        Ok(())
    }

    fn categories(&mut self, engine: &Engine, kind: Kind) -> Outcome {
        let categories = engine.categories(self.current()?, kind).map_err(say)?;
        if categories.is_empty() {
            println!("Rien ici. Si la source est nouvelle, lance « synchro ».");
        }
        for (at, category) in categories.iter().enumerate() {
            println!("{:4}. {} ({})", at + 1, clean(&category.name), category.count);
        }
        self.entries = categories.into_iter().map(|category| Entry::Category { kind, id: category.id }).collect();
        self.page = None;
        Ok(())
    }

    fn open(&mut self, engine: &Engine, number: &str) -> Outcome {
        match self.entry(number)? {
            Entry::Category { kind, id } => {
                self.page = Some((kind, id, 0));
                self.show_page(engine)
            }
            Entry::Item(item) if item.kind == Kind::Series => {
                let series = engine.series(item.source_id, &item.id).map_err(say)?;
                let progress = engine.series_progress(item.source_id, &item.id).map_err(say)?;
                self.show_series(&item, &series, |id| progress.get(id).copied());
                if let Some((next, _)) = engine.next_episode(item.source_id, &series).map_err(say)? {
                    let at = series.episodes().position(|(_, episode)| episode.id == next);
                    println!("À regarder : lire {}", at.map_or(1, |at| at + 1));
                }
                Ok(())
            }
            Entry::Item(item) if item.kind == Kind::Movie => {
                let movie = engine.movie(item.source_id, &item.id).map_err(say)?;
                println!("{}", clean(&movie.details.name));
                let facts = [
                    movie.details.release_date.clone(),
                    if movie.duration > 0 { timestamp(movie.duration) } else { String::new() },
                    movie.details.genres.join(", "),
                    movie.details.rating.map(|rating| format!("{rating:.1}/10")).unwrap_or_default(),
                ];
                println!(
                    "{}",
                    clean(&facts.into_iter().filter(|fact| !fact.is_empty()).collect::<Vec<_>>().join(" | "))
                );
                println!("{}", clean(&movie.details.plot));
                Ok(())
            }
            _ => Err("Une chaîne ou un épisode se lance avec « lire ».".into()),
        }
    }

    fn next_page(&mut self, engine: &Engine) -> Outcome {
        let (_, _, offset) = self.page.as_mut().ok_or("Ouvre d'abord une catégorie.")?;
        *offset += PAGE;
        self.show_page(engine)
    }

    fn show_page(&mut self, engine: &Engine) -> Outcome {
        let source_id = self.current()?;
        let Some((kind, id, offset)) = self.page.clone() else { return Ok(()) };
        let query = ItemQuery { source_id, kind, category: Some(&id), sort: Sort::Provider, offset, limit: PAGE };
        let items = engine.items(&query).map_err(say)?;
        let full = items.len() as u64 == PAGE;
        self.show_items(items);
        if full {
            println!("« suite » pour la page suivante.");
        }
        Ok(())
    }

    fn search(&mut self, engine: &Engine, words: &str) -> Outcome {
        let start = Instant::now();
        let items = engine.search(self.current()?, words, &Kind::ALL, 15).map_err(say)?;
        let took = start.elapsed();
        self.page = None;
        self.show_items(items);
        println!("Cherché en {:.0} ms.", took.as_secs_f64() * 1000.);
        Ok(())
    }

    fn show_items(&mut self, items: Vec<Item>) {
        if items.is_empty() {
            println!("Aucun résultat.");
        }
        for (at, item) in items.iter().enumerate() {
            let kind = match item.kind {
                Kind::Live => "chaîne",
                Kind::Movie => "film",
                Kind::Series => "série",
            };
            println!("{:4}. {} [{kind}]", at + 1, clean(&item.name));
        }
        self.entries = items.into_iter().map(Entry::Item).collect();
    }

    fn show_series(&mut self, item: &Item, series: &Series, progress: impl Fn(&str) -> Option<Resume>) {
        println!("{}", clean(&item.name));
        self.entries.clear();
        self.page = None;
        for (season, episode) in series.episodes() {
            let label = episode_label(season.number, episode.number);
            let state = match progress(&episode.id) {
                Some(entry) if entry.completed => " [vu]".to_string(),
                Some(entry) if entry.position > 0 => format!(" [arrêté à {}]", timestamp(entry.position)),
                _ => String::new(),
            };
            println!("{:4}. {label} {}{state}", self.entries.len() + 1, clean(&episode.title));
            self.entries.push(Entry::Episode {
                source_id: item.source_id,
                name: format!("{} {label}", item.name),
                target: Target::Episode { series_id: series.id.clone(), id: episode.id.clone() },
            });
        }
    }

    fn guide(&self, engine: &Engine, number: &str) -> Outcome {
        let Entry::Item(item) = self.entry(number)? else { return Err("Ce n'est pas une chaîne.".into()) };
        let programmes = engine.guide(item.source_id, &item.id, 5).map_err(say)?;
        if programmes.is_empty() {
            println!("Pas de programme pour cette chaîne.");
        }
        let now = now_ms() / 1000;
        for programme in programmes {
            let left = (programme.end - now) / 60;
            let when = if programme.start <= now && now < programme.end {
                format!("en ce moment, encore {left} min")
            } else {
                format!("dans {} min", (programme.start - now) / 60)
            };
            println!("  {} ({when})", clean(&programme.title));
        }
        Ok(())
    }

    fn favorite(&self, engine: &Engine, number: &str) -> Outcome {
        let Entry::Item(item) = self.entry(number)? else {
            return Err("Seuls les titres se mettent en favori.".into());
        };
        let same = |other: &Item| (other.source_id, other.kind, &other.id) == (item.source_id, item.kind, &item.id);
        let on = !engine.favorites().map_err(say)?.iter().any(|entry| same(&entry.item));
        engine.set_favorite(item.source_id, item.kind, &item.id, on).map_err(say)?;
        println!(
            "« {} » {} des favoris.",
            clean(&item.name),
            if on { "fait maintenant partie" } else { "ne fait plus partie" }
        );
        Ok(())
    }

    fn resume(&mut self, engine: &Engine) -> Outcome {
        let started = engine.continue_watching(15).map_err(say)?;
        if started.is_empty() {
            println!("Rien en cours.");
        }
        self.page = None;
        self.entries.clear();
        for (at, title) in started.into_iter().enumerate() {
            let Continue { source_id, id, name, episode, position, duration, .. } = title;
            let (name, target) = match episode {
                Some((episode, label)) => (format!("{name} {label}"), Target::Episode { series_id: id, id: episode }),
                None => (name, Target::Movie { id }),
            };
            let place = match (position, duration) {
                (0, _) => "pas commencé".to_string(),
                (_, 0) => timestamp(position),
                _ => format!("{} sur {}", timestamp(position), timestamp(duration)),
            };
            println!("{:4}. {} ({place})", at + 1, clean(&name));
            self.entries.push(Entry::Episode { source_id, name, target });
        }
        Ok(())
    }

    fn play(&self, engine: &Engine, number: &str) -> Outcome {
        let (source_id, name, target) = match self.entry(number)? {
            Entry::Episode { source_id, name, target } => (source_id, name, target),
            Entry::Item(item) => {
                let target = match item.kind {
                    Kind::Live => Target::Live { id: item.id },
                    Kind::Movie => Target::Movie { id: item.id },
                    Kind::Series => return Err("Ouvre la série, puis lance un épisode.".into()),
                };
                (item.source_id, item.name, target)
            }
            Entry::Category { .. } => return Err("Ouvre la catégorie, puis lance un titre.".into()),
        };
        println!("Dans la fenêtre : espace pour la pause, flèches pour avancer, f pour le plein écran, q pour fermer.");
        iptv_player::play(engine, source_id, &name, target, Output::Window, &AtomicBool::new(false), &|notice| {
            match notice {
                Notice::Started { name, from: Some(at), .. } => {
                    println!("{} à partir de {}", clean(&name), timestamp(at))
                }
                Notice::Started { name, .. } => println!("{}", clean(&name)),
                Notice::Playing
                | Notice::Waiting(_)
                | Notice::Paused(_)
                | Notice::At { .. }
                | Notice::Tracks { .. } => {}
                Notice::Retrying => println!("La chaîne a coupé, nouvel essai..."),
                Notice::NotSaved(error) => println!("Position non enregistrée : {error}"),
            }
        })
    }
}

fn nth_source(engine: &Engine, number: &str) -> Result<i64, String> {
    let at: usize = number.parse().map_err(|_| "Il faut le numéro d'une source.")?;
    let sources = engine.sources().map_err(say)?;
    sources.get(at.wrapping_sub(1)).map(|source| source.id).ok_or_else(|| "Cette source n'existe pas.".into())
}

fn sync(engine: &Engine, id: i64) -> Outcome {
    let start = Instant::now();
    println!("Téléchargement du catalogue...");
    let mut shown = "";
    let report = engine
        .sync(id, |progress| {
            let part = match progress.step {
                Step::Part(Kind::Live) => "chaînes",
                Step::Part(Kind::Movie) => "films",
                Step::Part(Kind::Series) => "séries",
                _ => "",
            };
            if !part.is_empty() && part != shown {
                println!("  {part}");
                shown = part;
            }
            ControlFlow::Continue(())
        })
        .map_err(say)?;
    println!(
        "{} chaînes, {} films et {} séries en {:.1} s ({} lignes inutilisables ignorées).",
        report.live,
        report.movies,
        report.series,
        start.elapsed().as_secs_f64(),
        report.skipped
    );
    Ok(())
}

fn account(engine: &Engine, id: i64) -> Outcome {
    let Some(account) = engine.account(id).map_err(say)? else {
        println!("Une adresse M3U n'a pas de compte à consulter.");
        return Ok(());
    };
    println!(
        "{}",
        match subscription(&account, now_ms() / 1000) {
            Subscription::Active => "Abonnement actif.".to_string(),
            Subscription::EndsIn(0) => "L'abonnement se termine aujourd'hui.".into(),
            Subscription::EndsIn(1) => "L'abonnement se termine demain.".into(),
            Subscription::EndsIn(days) => format!("L'abonnement se termine dans {days} jours."),
            Subscription::Expired => "Abonnement expiré.".into(),
            Subscription::Blocked => "Compte bloqué par le fournisseur.".into(),
        }
    );
    if let (Some(active), Some(most)) = (account.active_connections, account.max_connections) {
        println!("Connexions en cours : {active} sur {most}.");
    }
    Ok(())
}
