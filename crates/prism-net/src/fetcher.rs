//! The fetcher: a background runtime and an HTTP client, shared by every
//! fetch.

use std::sync::{Arc, Once};

use tokio::runtime::Runtime;

use crate::fetch::{FinishOnDrop, ProgressState};
use crate::{Blocking, Config, Fetch, NetError, Progress, Request};

/// Fetches resources on a background runtime of its own.
///
/// Clones share the runtime, the connection pool and the configuration.
/// When the last clone is dropped, the runtime shuts down without waiting:
/// fetches still running resolve to [`NetError::Cancelled`].
#[derive(Clone)]
pub struct Fetcher {
    inner: Arc<Inner>,
}

struct Inner {
    /// Taken when shutting down.
    runtime: Option<Runtime>,
    client: reqwest::Client,
    config: Arc<Config>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            // Don't hold up the app quitting for connections in flight.
            runtime.shutdown_background();
        }
    }
}

/// How many threads do the fetching. Network I/O is mostly waiting, so a
/// couple carry every request in flight.
const WORKER_THREADS: usize = 2;

impl Fetcher {
    /// Starts a fetcher's runtime and builds its HTTP client.
    ///
    /// Fails if the runtime can't start, a certificate in
    /// [`Config::extra_root_certs`] doesn't parse, or the system's TLS
    /// trust store can't be loaded; all as [`NetError::Internal`] or
    /// [`NetError::Tls`].
    pub fn new(config: Config) -> Result<Self, NetError> {
        install_crypto_provider();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(WORKER_THREADS)
            .thread_name("prism-net")
            .enable_all()
            .build()
            .map_err(|err| NetError::Internal(format!("couldn't start the runtime: {err}")))?;
        let client = {
            let _context = runtime.enter();
            crate::http::client(&config)?
        };
        Ok(Self {
            inner: Arc::new(Inner {
                runtime: Some(runtime),
                client,
                config: Arc::new(config),
            }),
        })
    }

    /// The configuration it was made with.
    pub fn config(&self) -> &Config {
        &self.inner.config
    }

    /// Starts fetching `request` in the background.
    ///
    /// `http`, `https`, `file` and `data` URLs are fetched; any other
    /// scheme resolves to [`NetError::UnsupportedScheme`].
    pub fn fetch(&self, request: impl Into<Request>) -> Fetch {
        let request = request.into();
        let state = Arc::new(ProgressState::default());
        let progress = Progress::new(state.clone());
        let client = self.inner.client.clone();
        let config = self.inner.config.clone();
        let handle = self.runtime().spawn(async move {
            let _finish = FinishOnDrop(state.clone());
            match request.url.scheme() {
                "http" | "https" => crate::http::fetch(&client, &config, &request, &state).await,
                "file" => crate::file::fetch(&config, &request, &state).await,
                "data" => crate::data::fetch(&config, &request, &state),
                scheme => Err(NetError::UnsupportedScheme(scheme.to_owned())),
            }
        });
        Fetch::new(handle, progress)
    }

    /// Runs `work` on the runtime's pool for blocking work, e.g. decoding,
    /// parsing and styling a fetched page, so it doesn't hold up the UI
    /// thread. Await the result from any executor.
    ///
    /// It resolves to [`NetError::Internal`] if `work` panics, and
    /// [`NetError::Cancelled`] if the fetcher shuts down before it starts.
    pub fn run_blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Blocking<T> {
        Blocking(self.runtime().spawn_blocking(work))
    }

    fn runtime(&self) -> &Runtime {
        self.inner
            .runtime
            .as_ref()
            .expect("the runtime lives until the fetcher is dropped")
    }
}

impl std::fmt::Debug for Fetcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fetcher")
            .field("config", &self.inner.config)
            .finish_non_exhaustive()
    }
}

/// Makes `ring` the process's TLS crypto provider, once. If the app has
/// already installed one, that one is used.
fn install_crypto_provider() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}
