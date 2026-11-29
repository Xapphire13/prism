//! A fetch in flight: the future to await, a handle to cancel it with, and
//! its progress.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use tokio::task::{AbortHandle, JoinError, JoinHandle};

use crate::{NetError, Response};

/// A fetch running on its [`Fetcher`](crate::Fetcher)'s runtime.
///
/// Await it, from any executor, for its [`Response`]. Dropping it cancels
/// the fetch, as [`Canceller::cancel`] does.
#[must_use = "dropping a Fetch cancels it"]
pub struct Fetch {
    handle: JoinHandle<Result<Response, NetError>>,
    progress: Progress,
}

impl Fetch {
    pub(crate) fn new(handle: JoinHandle<Result<Response, NetError>>, progress: Progress) -> Self {
        Self { handle, progress }
    }

    /// A handle that cancels this fetch, from any thread.
    pub fn canceller(&self) -> Canceller {
        Canceller(self.handle.abort_handle())
    }

    /// How much of the body has arrived.
    pub fn progress(&self) -> Progress {
        self.progress.clone()
    }
}

impl Future for Fetch {
    type Output = Result<Response, NetError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.handle)
            .poll(cx)
            .map(|joined| joined.unwrap_or_else(|err| Err(join_error(err))))
    }
}

impl Drop for Fetch {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

/// Cancels a [`Fetch`] from anywhere: the request stops at once, whether
/// it's resolving the host, connecting or reading, and the `Fetch` resolves
/// to [`NetError::Cancelled`]. Cancelling a finished fetch does nothing.
#[derive(Clone, Debug)]
pub struct Canceller(AbortHandle);

impl Canceller {
    /// Cancels the fetch.
    pub fn cancel(&self) {
        self.0.abort();
    }
}

/// How much of a fetch's body has arrived, readable from any thread.
///
/// It counts the final response's body, after any redirects, as it's
/// decompressed. Each clone remembers which changes it has seen, for
/// [`changed`](Self::changed).
#[derive(Clone, Debug)]
pub struct Progress {
    state: Arc<ProgressState>,
    seen: u64,
}

/// No expected size.
const UNKNOWN: u64 = u64::MAX;

#[derive(Debug)]
pub(crate) struct ProgressState {
    received: AtomicU64,
    expected: AtomicU64,
    /// Bumped by every update.
    version: AtomicU64,
    finished: AtomicBool,
    wakers: Mutex<Vec<Waker>>,
}

impl Default for ProgressState {
    fn default() -> Self {
        Self {
            received: AtomicU64::new(0),
            expected: AtomicU64::new(UNKNOWN),
            version: AtomicU64::new(0),
            finished: AtomicBool::new(false),
            wakers: Mutex::new(Vec::new()),
        }
    }
}

impl ProgressState {
    /// Records that `received` bytes of the body have arrived, out of
    /// `expected` if that's known.
    pub(crate) fn set(&self, received: u64, expected: Option<u64>) {
        self.received.store(received, Ordering::Relaxed);
        self.expected
            .store(expected.unwrap_or(UNKNOWN), Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Release);
        self.wake();
    }

    /// Records that the fetch has finished, however it ended.
    fn finish(&self) {
        self.finished.store(true, Ordering::Release);
        self.wake();
    }

    fn wake(&self) {
        let wakers = std::mem::take(&mut *self.wakers.lock().unwrap());
        for waker in wakers {
            waker.wake();
        }
    }
}

/// Marks a fetch's progress finished when its task ends, including when
/// it's cancelled and its future dropped.
pub(crate) struct FinishOnDrop(pub(crate) Arc<ProgressState>);

impl Drop for FinishOnDrop {
    fn drop(&mut self) {
        self.0.finish();
    }
}

impl Progress {
    pub(crate) fn new(state: Arc<ProgressState>) -> Self {
        Self { state, seen: 0 }
    }

    /// The bytes of the body that have arrived.
    pub fn received(&self) -> u64 {
        self.state.received.load(Ordering::Relaxed)
    }

    /// The body's size, if the server said (`Content-Length`) and the body
    /// isn't compressed.
    pub fn expected(&self) -> Option<u64> {
        let expected = self.state.expected.load(Ordering::Relaxed);
        (expected != UNKNOWN).then_some(expected)
    }

    /// How much has arrived, from 0 to 1, if the size is known.
    pub fn fraction(&self) -> Option<f64> {
        let expected = self.expected()?;
        if expected == 0 {
            return Some(1.0);
        }
        Some((self.received() as f64 / expected as f64).min(1.0))
    }

    /// Whether the fetch has finished, however it ended.
    pub fn is_finished(&self) -> bool {
        self.state.finished.load(Ordering::Acquire)
    }

    /// Waits for progress this clone hasn't seen yet, resolving to `true`,
    /// or to `false` once the fetch has finished and every change has been
    /// seen. Changes made while nobody waits are merged into one, so a
    /// loop like this keeps a UI up to date without falling behind:
    ///
    /// ```no_run
    /// # async fn show(mut progress: prism_net::Progress) {
    /// while progress.changed().await {
    ///     println!("{:?}", progress.fraction());
    /// }
    /// # }
    /// ```
    pub fn changed(&mut self) -> Changed<'_> {
        Changed { progress: self }
    }
}

/// The future [`Progress::changed`] returns.
#[must_use = "futures do nothing unless awaited"]
#[derive(Debug)]
pub struct Changed<'a> {
    progress: &'a mut Progress,
}

impl Future for Changed<'_> {
    type Output = bool;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<bool> {
        let check = |progress: &mut Progress| {
            // Read `finished` first: a final update happens before it's set,
            // so it can't be missed.
            let finished = progress.state.finished.load(Ordering::Acquire);
            let version = progress.state.version.load(Ordering::Acquire);
            if version != progress.seen {
                progress.seen = version;
                Some(true)
            } else if finished {
                Some(false)
            } else {
                None
            }
        };
        if let Some(changed) = check(self.progress) {
            return Poll::Ready(changed);
        }
        {
            let mut wakers = self.progress.state.wakers.lock().unwrap();
            if !wakers.iter().any(|w| w.will_wake(cx.waker())) {
                wakers.push(cx.waker().clone());
            }
        }
        // An update may have landed while the waker was being registered.
        match check(self.progress) {
            Some(changed) => Poll::Ready(changed),
            None => Poll::Pending,
        }
    }
}

/// Work running on a [`Fetcher`](crate::Fetcher)'s blocking pool, from
/// [`Fetcher::run_blocking`](crate::Fetcher::run_blocking). Await it, from
/// any executor, for the work's result.
///
/// Dropping it doesn't stop the work, which runs to the end and is
/// discarded.
#[must_use = "futures do nothing unless awaited"]
pub struct Blocking<T>(pub(crate) JoinHandle<T>);

impl<T> Future for Blocking<T> {
    type Output = Result<T, NetError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0)
            .poll(cx)
            .map(|r| r.map_err(join_error))
    }
}

/// A task that didn't finish: cancelled (or its runtime shut down), or
/// panicked.
fn join_error(err: JoinError) -> NetError {
    if err.is_cancelled() {
        return NetError::Cancelled;
    }
    let panic = err.into_panic();
    let message = panic
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a background task panicked".to_owned());
    NetError::Internal(message)
}
