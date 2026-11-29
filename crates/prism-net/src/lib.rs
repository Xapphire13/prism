//! Fetching resources for Prism: over HTTP(S), and from `file:` and
//! `data:` URLs.
//!
//! A [`Fetcher`] owns a small background runtime that does the network and
//! file I/O. [`Fetcher::fetch`] starts a request there and returns a
//! [`Fetch`], a future any executor can await, such as FernUI's `spawn` on
//! the UI thread. It resolves to a [`Response`] holding the final URL after
//! redirects, the status, the headers and the body's bytes, or a
//! [`NetError`]. Dropping the `Fetch`, or calling [`Canceller::cancel`],
//! stops the request wherever it is, mid-connect included.
//!
//! This crate knows nothing about HTML or CSS: it hands back bytes and the
//! response's [`ContentType`], and each format decodes its own text.
//!
//! ```no_run
//! # async fn load() -> Result<(), prism_net::NetError> {
//! use prism_net::{Config, Fetcher, Request, Url};
//!
//! let fetcher = Fetcher::new(Config::default())?;
//! let url = Url::parse("https://example.com/").unwrap();
//! let response = fetcher.fetch(Request::new(url)).await?;
//! println!("{} from {}", response.status, response.url);
//! # Ok(())
//! # }
//! ```

mod config;
mod content_type;
mod data;
mod error;
mod fetch;
mod fetcher;
mod file;
mod http;
mod request;
mod response;

pub use url::Url;

pub use self::config::Config;
pub use self::content_type::ContentType;
pub use self::error::NetError;
pub use self::fetch::{Blocking, Canceller, Changed, Fetch, Progress};
pub use self::fetcher::Fetcher;
pub use self::request::{Destination, Request};
pub use self::response::Response;
