//! Le moteur du lecteur IPTV, sans interface : ce que la fenêtre et l'outil en
//! ligne de commande partagent.
//!
//! [`Engine`] est le point d'entrée. Ses appels sont bloquants : ceux qui
//! contactent le fournisseur se font hors du fil de l'interface.
mod catalog;
pub mod categories;
mod engine;
mod error;
pub mod http;
mod loading;
mod m3u;
mod model;
mod place;
pub mod playback;
pub mod progress;
mod store;
mod text;
pub mod time;
pub mod vault;
mod xtream;

pub use engine::{Access, Before, Engine, ItemQuery, Listed, Settings, Sort, SyncReport, Theme};
pub use error::{Error, Result};
pub use loading::{Progress, Step};
pub use model::*;
pub use place::{Place, Screen};
pub use progress::{Continue, Resume};
