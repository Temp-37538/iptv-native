use thiserror::Error;

/// What can go wrong, worded for the user. No variant carries an address or a
/// credential: an error can be shown and logged as it is.
#[derive(Debug, Error)]
pub enum Error {
    #[error("Adresse invalide : il faut une adresse http ou https")]
    InvalidAddress,
    #[error("L'identifiant et le mot de passe sont obligatoires")]
    MissingCredentials,
    #[error("Le fournisseur est injoignable")]
    Unreachable,
    #[error("Le fournisseur ne répond pas assez vite")]
    Timeout,
    #[error("Le fournisseur a répondu par une erreur (HTTP {0})")]
    Http(u16),
    #[error("Le fournisseur a refusé l'identifiant ou le mot de passe")]
    Rejected,
    #[error("Réponse illisible du fournisseur")]
    InvalidResponse,
    #[error("Réponse trop volumineuse du fournisseur")]
    TooLarge,
    #[error("Cette adresse ne contient pas de playlist M3U utilisable")]
    InvalidPlaylist,
    #[error("Le fournisseur refuse le téléchargement de la playlist (HTTP 884)")]
    PlaylistRefused,
    #[error("Le fournisseur a renvoyé un catalogue vide")]
    EmptyCatalog,
    #[error("Cette source est déjà enregistrée")]
    AlreadyAdded,
    #[error("La source a été modifiée pendant la synchronisation")]
    SourceChanged,
    #[error("Une synchronisation est déjà en cours pour cette source")]
    Busy,
    #[error("Introuvable")]
    NotFound,
    #[error("Contenu bloqué par le verrou adulte ou dans une catégorie masquée")]
    Blocked,
    #[error("Coffre du système : {0}")]
    Vault(String),
    #[error("Base de données : {0}")]
    Database(#[from] rusqlite::Error),
    #[error("Cette base a été créée par une version plus récente de l'application")]
    NewerDatabase,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
