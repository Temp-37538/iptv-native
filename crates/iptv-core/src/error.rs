use thiserror::Error;

/// What can go wrong, worded for the user. No variant carries an address or a
/// credential: an error can be shown and logged as it is.
#[derive(Debug, Error)]
pub enum Error {
    #[error("Invalid address: it must start with http or https")]
    InvalidAddress,
    #[error("Username and password are required")]
    MissingCredentials,
    #[error("Playlist server is unreachable")]
    Unreachable,
    #[error("The connection to the playlist server was lost")]
    Lost,
    #[error("The playlist server timed out")]
    Timeout,
    #[error("The playlist server found nothing at this address (HTTP 404). Check it, or try again later")]
    NothingThere,
    #[error("The playlist server answered with an error (HTTP {0})")]
    Http(u16),
    #[error("The playlist server refused the username or password")]
    Rejected,
    #[error("Unreadable answer from the playlist server")]
    InvalidResponse,
    #[error("The playlist server's answer is too large")]
    TooLarge,
    #[error("This address holds no usable M3U playlist")]
    InvalidPlaylist,
    #[error("The playlist server refused the M3U download (HTTP 884)")]
    PlaylistRefused,
    #[error(
        "This server has no secure connection: your username and password could be read on the network. To use it anyway, type http:// in front of its address"
    )]
    NotSecure,
    #[error("Your subscription has expired. Renew it with your provider, then try again")]
    Expired,
    #[error("Your provider has blocked this account")]
    AccountBlocked,
    #[error("The playlist server sent an empty catalog")]
    EmptyCatalog,
    #[error("You have already added this playlist")]
    AlreadyAdded,
    #[error("The playlist changed while it was refreshing")]
    SourceChanged,
    #[error("This playlist is already refreshing")]
    Busy,
    #[error("Stopped")]
    Stopped,
    #[error("Not found")]
    NotFound,
    #[error("Blocked by the adult lock, or in a hidden category")]
    Blocked,
    #[error("Wrong code")]
    WrongCode,
    #[error("The code is 4 digits")]
    InvalidCode,
    #[error("Credential Manager: {0}")]
    Vault(String),
    #[error("Database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("This database was made by a newer version of the app")]
    NewerDatabase,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
