//! Requests to the provider: bounded in time and size, and errors that never
//! repeat the address, which holds the credentials.
use crate::{
    Error, Result,
    loading::{Meter, Progress},
};
use base64::Engine as _;
use serde::de::DeserializeOwned;
use std::{
    cell::Cell,
    io::{self, BufRead, Read},
    rc::Rc,
    time::Duration,
};
use ureq::{Agent, config::RedirectAuthHeaders};
use url::Url;

/// A large provider's film list is around 100 MB of JSON.
pub const MAX_LISTING_BYTES: u64 = 512 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 12 * 1024 * 1024;
const MAX_ANSWER_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct HttpOptions {
    pub user_agent: String,
    pub connect_timeout: Duration,
    /// For an account check, a film's page, a guide.
    pub answer_timeout: Duration,
    /// For a whole listing or M3U file.
    pub listing_timeout: Duration,
    /// The waits before a catalogue refused for a moment is asked for again,
    /// one after the other.
    pub pauses: Vec<Duration>,
}

impl Default for HttpOptions {
    fn default() -> Self {
        Self {
            user_agent: concat!("iptv-native/", env!("CARGO_PKG_VERSION")).into(),
            connect_timeout: Duration::from_secs(10),
            answer_timeout: Duration::from_secs(20),
            listing_timeout: Duration::from_secs(180),
            pauses: [1, 2, 4].map(Duration::from_secs).into(),
        }
    }
}

#[derive(Clone)]
pub struct Http {
    agent: Agent,
    options: HttpOptions,
}

/// Stops a body past its limit, and remembers that it did.
struct Limited<R> {
    inner: R,
    left: u64,
    exceeded: Rc<Cell<bool>>,
}

impl<R: Read> Read for Limited<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buffer)?;
        if read as u64 > self.left {
            self.exceeded.set(true);
            return Err(io::Error::other("too large"));
        }
        self.left -= read as u64;
        Ok(read)
    }
}

pub(crate) struct Body {
    pub status: u16,
    reader: Limited<Box<dyn Read>>,
}

impl Body {
    fn io_error(exceeded: &Cell<bool>, kind: io::ErrorKind) -> Error {
        if exceeded.get() {
            Error::TooLarge
        } else if kind == io::ErrorKind::TimedOut {
            Error::Timeout
        } else {
            Error::Lost
        }
    }

    fn ok(self) -> Result<Self> {
        match self.status {
            200..=299 => Ok(self),
            status => Err(refused(status)),
        }
    }

    pub fn bytes(mut self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        match self.reader.read_to_end(&mut bytes) {
            Ok(_) => Ok(bytes),
            Err(error) => Err(Self::io_error(&self.reader.exceeded, error.kind())),
        }
    }

    /// Gives the body to `visit` line by line as it arrives, `limit` bytes at
    /// most.
    pub fn lines(mut self, limit: u64, mut visit: impl FnMut(&str) -> Result<()>) -> Result<()> {
        self.reader.left = self.reader.left.min(limit);
        let exceeded = self.reader.exceeded.clone();
        let mut reader = io::BufReader::with_capacity(64 * 1024, self.reader);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => return Ok(()),
                Ok(_) => visit(&String::from_utf8_lossy(&line))?,
                Err(error) => return Err(Self::io_error(&exceeded, error.kind())),
            }
        }
    }

    /// Gives the body to `parse` as it arrives.
    pub fn parse<T>(self, parse: impl FnOnce(&mut dyn Read) -> serde_json::Result<T>) -> Result<T> {
        let exceeded = self.reader.exceeded.clone();
        let mut reader = io::BufReader::with_capacity(64 * 1024, self.reader);
        parse(&mut reader).map_err(|error| match error.io_error_kind() {
            Some(kind) => Self::io_error(&exceeded, kind),
            None => Error::InvalidResponse,
        })
    }
}

impl Http {
    pub fn new(options: HttpOptions) -> Self {
        let agent = Agent::config_builder()
            .user_agent(&options.user_agent)
            .timeout_connect(Some(options.connect_timeout))
            .http_status_as_error(false)
            .max_redirects(5)
            .redirect_auth_headers(RedirectAuthHeaders::SameHost)
            .build()
            .into();
        Self { agent, options }
    }

    /// Any status is a success here: the caller decides.
    pub(crate) fn get(&self, url: &Url, listing: bool) -> Result<Body> {
        let (address, authorization) = without_userinfo(url);
        let (timeout, limit) = if listing {
            (self.options.listing_timeout, MAX_LISTING_BYTES)
        } else {
            (self.options.answer_timeout, MAX_ANSWER_BYTES)
        };
        let mut request = self.agent.get(address.as_str()).config().timeout_global(Some(timeout)).build();
        if let Some(authorization) = authorization {
            request = request.header("authorization", authorization);
        }
        let response = request.call().map_err(|error| match error {
            // No connection at all: Windows insists for a while on a closed port.
            ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => Error::Unreachable,
            ureq::Error::Timeout(_) => Error::Timeout,
            ureq::Error::BadUri(_) => Error::InvalidAddress,
            _ => Error::Unreachable,
        })?;
        Ok(Body {
            status: response.status().as_u16(),
            reader: Limited {
                // ureq's own limit would come first and look like a lost connection.
                inner: Box::new(response.into_body().into_with_config().limit(u64::MAX).reader()),
                left: limit,
                exceeded: Rc::default(),
            },
        })
    }

    pub(crate) fn get_ok(&self, url: &Url, listing: bool) -> Result<Body> {
        self.get(url, listing)?.ok()
    }

    pub(crate) fn image(&self, address: &str, answered: impl FnOnce()) -> Result<Vec<u8>> {
        let body = self.get(&web_address(address)?, false)?;
        answered();
        let bytes = body.ok()?.bytes()?;
        if bytes.len() > MAX_IMAGE_BYTES { Err(Error::TooLarge) } else { Ok(bytes) }
    }

    /// `ask`, again after each pause while the provider refuses for what may
    /// pass: some answer 404 to the first requests that follow a login.
    pub(crate) fn insist<T>(&self, meter: &mut Meter, progress: Progress, ask: impl Fn() -> Result<T>) -> Result<T> {
        for pause in &self.options.pauses {
            match ask() {
                Err(Error::NothingThere | Error::Http(429 | 500..=599)) => meter.wait(*pause, progress)?,
                answer => return answer,
            }
        }
        ask()
    }

    pub(crate) fn json<T: DeserializeOwned>(&self, url: &Url) -> Result<T> {
        self.get_ok(url, false)?.parse(|reader| serde_json::from_reader(reader))
    }
}

/// Why a provider answers with a status that is not a success.
pub(crate) fn refused(status: u16) -> Error {
    match status {
        401 | 403 => Error::Rejected,
        404 => Error::NothingThere,
        status => Error::Http(status),
    }
}

/// `https://user:password@host/...` asks for a Basic header, not for the
/// credentials in the request line.
fn without_userinfo(url: &Url) -> (Url, Option<String>) {
    let mut url = url.clone();
    if url.username().is_empty() && url.password().is_none() {
        return (url, None);
    }
    let decode = |text: &str| percent_decode(text);
    let pair = format!("{}:{}", decode(url.username()), decode(url.password().unwrap_or_default()));
    // Both only fail on addresses without a host, which `web_address` refuses.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    let encoded = base64::engine::general_purpose::STANDARD.encode(pair);
    (url, Some(format!("Basic {encoded}")))
}

fn percent_decode(text: &str) -> String {
    // The query parser of `url` also turns "+" into a space.
    let query = format!("v={}", text.replace('+', "%2B"));
    url::form_urlencoded::parse(query.as_bytes()).next().map(|(_, value)| value.into_owned()).unwrap_or_default()
}

/// An http(s) address with a host.
pub(crate) fn web_address(text: &str) -> Result<Url> {
    let url = Url::parse(text.trim()).map_err(|_| Error::InvalidAddress)?;
    if matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(|host| !host.is_empty()) {
        Ok(url)
    } else {
        Err(Error::InvalidAddress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn userinfo_becomes_a_basic_header() {
        let url = web_address("https://al%40ice:s3%2Bcret@cdn.example/live/a.m3u8").unwrap();
        let (clean, header) = without_userinfo(&url);
        assert_eq!(clean.as_str(), "https://cdn.example/live/a.m3u8");
        let expected = base64::engine::general_purpose::STANDARD.encode("al@ice:s3+cret");
        assert_eq!(header.unwrap(), format!("Basic {expected}"));
        assert_eq!(without_userinfo(&clean).1, None);
    }

    #[test]
    fn only_web_addresses_are_accepted() {
        assert!(web_address(" http://host:8080/a ").is_ok());
        for bad in ["", "host", "file:///etc/passwd", "ftp://host/a", "javascript:alert(1)"] {
            assert!(web_address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_body_past_its_limit_is_reported_as_too_large() {
        let body = |left| Body {
            status: 200,
            reader: Limited { inner: Box::new(&b"[1,2,3]"[..]), left, exceeded: Rc::default() },
        };
        assert!(matches!(body(3).bytes(), Err(Error::TooLarge)));
        assert!(matches!(body(3).parse(|r| serde_json::from_reader::<_, Vec<i64>>(r)), Err(Error::TooLarge)));
        assert_eq!(body(7).parse(|r| serde_json::from_reader::<_, Vec<i64>>(r)).unwrap(), [1, 2, 3]);
    }
}
