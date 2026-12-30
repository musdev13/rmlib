use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::Activity;
use super::link::{Failure, Link};

/// Discord takes five updates in twenty seconds.
const PAUSE: Duration = Duration::from_secs(5);
/// Nothing else tells that Discord was closed.
const CHECK: Duration = Duration::from_secs(15);

#[derive(Clone, Copy)]
pub(super) struct Pace {
    pub pause: Duration,
    pub check: Duration,
}

#[derive(Default)]
struct State {
    wanted: Option<Activity>,
    shown: Option<Activity>,
    refusal: Option<String>,
    closing: bool,
    done: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

/// The activity of one Discord application, shown from a thread of its own, which finds
/// Discord whenever it is opened. Dropping this takes the activity away.
pub struct Presence {
    shared: Arc<Shared>,
}

impl Presence {
    /// `application` is the number on <https://discord.com/developers/applications>.
    pub fn new(application: u64) -> Self {
        Self::start(application, None, Pace::NORMAL)
    }

    /// For a Discord in an unusual place: the path of its named pipe or socket.
    pub fn at(application: u64, channel: impl Into<PathBuf>) -> Self {
        Self::start(application, Some(channel.into()), Pace::NORMAL)
    }

    pub(super) fn start(application: u64, channel: Option<PathBuf>, pace: Pace) -> Self {
        let shared = Arc::new(Shared::default());
        let worker = Arc::clone(&shared);
        let thread = std::thread::Builder::new().name("discord".into());
        let started = thread.spawn(move || {
            work(&worker, application, channel.as_deref(), pace);
            worker.change(|state| state.done = true);
        });
        if started.is_err() {
            shared.change(|state| state.done = true);
        }
        Self { shared }
    }

    /// Returns at once; two updates are at least five seconds apart.
    pub fn set(&self, activity: Option<Activity>) {
        self.shared.change(|state| state.wanted = activity);
    }

    /// Whether Discord has the activity set last.
    pub fn is_shown(&self) -> bool {
        let state = self.shared.lock();
        state.shown.is_some() && state.shown == state.wanted
    }

    /// What Discord said if it does not know the application.
    pub fn refusal(&self) -> Option<String> {
        self.shared.lock().refusal.clone()
    }

    /// Takes the activity away and waits for that, but not longer than `limit`.
    pub fn close(&self, limit: Duration) {
        self.shared.change(|state| state.closing = true);
        let state = self.shared.lock();
        let _ = self
            .shared
            .changed
            .wait_timeout_while(state, limit, |state| !state.done);
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        self.shared.change(|state| state.closing = true);
    }
}

impl Pace {
    const NORMAL: Self = Self {
        pause: PAUSE,
        check: CHECK,
    };
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.lock());
        self.changed.notify_all();
    }

    /// Waits for a change, or for `limit`. `false` once it is time to end.
    fn next(&self, limit: Option<Duration>) -> bool {
        let idle = |state: &mut State| !state.closing && state.wanted == state.shown;
        let state = self.lock();
        let state = match limit {
            Some(limit) => {
                let waited = self.changed.wait_timeout_while(state, limit, idle);
                waited.unwrap_or_else(PoisonError::into_inner).0
            }
            None => {
                let waited = self.changed.wait_while(state, idle);
                waited.unwrap_or_else(PoisonError::into_inner)
            }
        };
        !state.closing
    }

    fn rest(&self, pause: Duration) {
        let state = self.lock();
        let _ = self
            .changed
            .wait_timeout_while(state, pause, |state| !state.closing);
    }
}

fn work(shared: &Shared, application: u64, channel: Option<&Path>, pace: Pace) {
    let mut link: Option<Link> = None;
    while shared.next(link.is_some().then_some(pace.check)) {
        if link.is_none() {
            match Link::open(application, channel) {
                Ok(open) => link = Some(open),
                Err(Failure::Gone) => {}
                Err(Failure::Refused(reason)) => {
                    return shared.change(|state| state.refusal = Some(reason));
                }
            }
        }
        if let Some(open) = &mut link {
            // Only now: connecting can take long
            let (wanted, known) = {
                let state = shared.lock();
                (state.wanted.clone(), state.wanted == state.shown)
            };
            let there = if known {
                open.ping()
            } else {
                open.show(wanted.as_ref())
            };
            let shown = wanted.filter(|_| there);
            // With nothing to show there is nothing to be connected for
            if shown.is_none() {
                link = None;
            }
            shared.change(|state| state.shown = shown);
        }
        shared.rest(pace.pause);
    }
    if let Some(open) = &mut link {
        open.show(None);
    }
    shared.change(|state| state.shown = None);
}
