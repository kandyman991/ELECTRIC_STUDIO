//! The assistant as the app (or the CLI) holds it: a conversation about one project, answered on
//! a background thread so the interface never waits for a model.
//!
//! - **Non-blocking.** Provider checks and answers run on worker threads; [`Assistant::poll`]
//!   applies their updates without waiting.
//! - **One question at a time** (concurrency bound); a second is refused while one runs.
//! - **Stop and clear** cancel the running exchange (its socket is shut, the thread ends).
//! - **Isolation.** Every update carries the id of the job that produced it; an update from a
//!   stopped, cleared or superseded job is dropped. [`Assistant::observe`] is told which
//!   project is open: another project clears the conversation and stops what runs, so nothing
//!   about one project is ever shown under another. Answers keep the revision they were made
//!   at; the interface marks them when the project has changed since.
//! - **Nothing is persisted.** The conversation lives in memory only.
//! - **Shutdown** cancels everything and waits a bounded time for the threads.

use crate::engine::{self, Answer, Event, Limits, Snapshot};
use crate::error::{AssistError, Result};
use crate::http::Cancel;
use crate::provider::{ModelInfo, Provider, ProviderStatus};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// How the provider looks from here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderState {
    Unknown,
    Checking,
    Available { status: ProviderStatus, models: Vec<ModelInfo> },
    Unavailable(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum EntryState {
    Running,
    Done(Box<Answer>),
    Failed(String),
    Stopped,
}

/// One question and what came of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: u64,
    pub question: String,
    pub model: String,
    /// The editor revision the question was asked at.
    pub revision: u64,
    /// The text streamed so far in the current model turn.
    pub streaming: String,
    /// What the assistant did: queries run, calls refused.
    pub activity: Vec<String>,
    pub state: EntryState,
}

enum Update {
    Probe(Result<(ProviderStatus, Vec<ModelInfo>)>),
    Event(Event),
    Finished(Result<Answer>),
}

struct Job {
    id: u64,
    cancel: Cancel,
    done: Receiver<()>,
}

pub struct Assistant {
    provider: Arc<dyn Provider>,
    pub limits: Limits,
    tx: Sender<(u64, Update)>,
    rx: Receiver<(u64, Update)>,
    job: Option<Job>,
    probe: Option<Job>,
    next: u64,
    project: Option<String>,
    pub provider_state: ProviderState,
    pub entries: Vec<Entry>,
}

impl std::fmt::Debug for Assistant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Assistant")
            .field("provider", &self.provider.name())
            .field("entries", &self.entries.len())
            .finish()
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .map(|_| ())
        .map_err(|e| AssistError::Unavailable { endpoint: "worker thread".into(), reason: e.to_string() })
}

impl Assistant {
    pub fn new(provider: Arc<dyn Provider>) -> Assistant {
        let (tx, rx) = channel();
        Assistant {
            provider,
            limits: Limits::default(),
            tx,
            rx,
            job: None,
            probe: None,
            next: 1,
            project: None,
            provider_state: ProviderState::Unknown,
            entries: Vec::new(),
        }
    }

    pub fn provider(&self) -> &dyn Provider {
        self.provider.as_ref()
    }

    /// Replace the provider (another endpoint): stops what runs.
    pub fn set_provider(&mut self, provider: Arc<dyn Provider>) {
        self.stop();
        self.cancel_probe();
        self.provider = provider;
        self.provider_state = ProviderState::Unknown;
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// The project the conversation is about.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// Tell the assistant which project is open. Another project (or none) stops what runs and
    /// clears the conversation.
    pub fn observe(&mut self, key: Option<&str>) {
        if self.project.as_deref() != key {
            self.clear();
            self.project = key.map(str::to_owned);
        }
    }

    /// Check the provider and list its models, in the background.
    pub fn refresh(&mut self) {
        self.cancel_probe();
        let id = self.next;
        self.next += 1;
        let (cancel, (done_tx, done)) = (Cancel::new(), channel());
        let (provider, tx, c) = (self.provider.clone(), self.tx.clone(), cancel.clone());
        let started = spawn("assistant-probe", move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            let r = provider.status(deadline, &c).and_then(|s| provider.models(deadline, &c).map(|m| (s, m)));
            let _ = tx.send((id, Update::Probe(r)));
            let _ = done_tx.send(());
        });
        match started {
            Ok(()) => {
                self.provider_state = ProviderState::Checking;
                self.probe = Some(Job { id, cancel, done });
            }
            Err(e) => self.provider_state = ProviderState::Unavailable(e.to_string()),
        }
    }

    fn cancel_probe(&mut self) {
        if let Some(p) = self.probe.take() {
            p.cancel.cancel();
        }
    }

    /// Ask a question about `snapshot` (which must be of the observed project). Refused while
    /// another runs, when the assistant is off for the project, or for another project.
    pub fn ask(&mut self, snapshot: Snapshot, model: &str, question: &str) -> Result<()> {
        if self.job.is_some() {
            return Err(AssistError::Busy);
        }
        if !snapshot.policy.enabled {
            return Err(AssistError::Disabled);
        }
        if self.project.as_deref() != Some(snapshot.key.as_str()) {
            self.observe(Some(&snapshot.key));
        }
        let history: Vec<(String, String)> = self
            .entries
            .iter()
            .rev()
            .filter(|e| e.revision == snapshot.revision)
            .filter_map(|e| match &e.state {
                EntryState::Done(a) => Some((e.question.clone(), a.text.clone())),
                _ => None,
            })
            .take(self.limits.history_turns)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let id = self.next;
        self.next += 1;
        let (cancel, (done_tx, done)) = (Cancel::new(), channel());
        let (provider, tx, c, limits) = (self.provider.clone(), self.tx.clone(), cancel.clone(), self.limits);
        let (m, q) = (model.to_owned(), question.to_owned());
        let revision = snapshot.revision;
        spawn("assistant-answer", move || {
            let events = tx.clone();
            let r = engine::ask(provider.as_ref(), &m, &snapshot, &history, &q, &limits, &c, &mut |e| {
                let _ = events.send((id, Update::Event(e)));
            });
            let _ = tx.send((id, Update::Finished(r)));
            let _ = done_tx.send(());
        })?;
        self.entries.push(Entry {
            id,
            question: question.trim().to_owned(),
            model: model.to_owned(),
            revision,
            streaming: String::new(),
            activity: Vec::new(),
            state: EntryState::Running,
        });
        self.job = Some(Job { id, cancel, done });
        Ok(())
    }

    /// Stop the running answer, if any.
    pub fn stop(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.cancel();
            if let Some(e) = self.entries.iter_mut().find(|e| e.id == job.id) {
                e.state = EntryState::Stopped;
            }
        }
    }

    /// Stop and forget the conversation.
    pub fn clear(&mut self) {
        self.stop();
        self.entries.clear();
    }

    /// Apply what the workers sent, without waiting. Returns whether anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok((id, update)) = self.rx.try_recv() {
            match update {
                Update::Probe(r) => {
                    if self.probe.as_ref().is_some_and(|p| p.id == id) {
                        self.probe = None;
                        self.provider_state = match r {
                            Ok((status, models)) => ProviderState::Available { status, models },
                            Err(e) => ProviderState::Unavailable(e.to_string()),
                        };
                        changed = true;
                    }
                }
                // Only the running job's updates count; anything else is stale.
                Update::Event(e) if self.job.as_ref().is_some_and(|j| j.id == id) => {
                    if let Some(entry) = self.entries.iter_mut().find(|x| x.id == id) {
                        match e {
                            Event::Text { delta, .. } => entry.streaming.push_str(&delta),
                            Event::Working { .. } => entry.streaming.clear(),
                            Event::Query { name, ok, detail, .. } => {
                                entry.activity.push(format!("{} {name}: {detail}", if ok { "read" } else { "failed" }))
                            }
                            Event::Refused { name, reason } => entry.activity.push(format!("refused {name}: {reason}")),
                        }
                        changed = true;
                    }
                }
                Update::Finished(r) if self.job.as_ref().is_some_and(|j| j.id == id) => {
                    self.job = None;
                    if let Some(entry) = self.entries.iter_mut().find(|x| x.id == id) {
                        entry.state = match r {
                            Ok(a) => EntryState::Done(Box::new(a)),
                            Err(AssistError::Cancelled) => EntryState::Stopped,
                            Err(e) => {
                                if matches!(e, AssistError::Unavailable { .. } | AssistError::Disconnected(_)) {
                                    self.provider_state = ProviderState::Unavailable(e.to_string());
                                }
                                EntryState::Failed(e.to_string())
                            }
                        };
                    }
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }

    /// Wait (up to `timeout`) for the running answer to finish, applying updates. For tests and
    /// the command line; the app only polls.
    pub fn wait(&mut self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        loop {
            self.poll();
            if self.job.is_none() {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Like [`Assistant::wait`] for the provider check.
    pub fn wait_probe(&mut self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        loop {
            self.poll();
            if self.probe.is_none() {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Cancel everything and wait for the workers, at most `timeout` in all. Returns whether
    /// they all ended in time (a worker that doesn't is left to end on its own).
    pub fn shutdown(&mut self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        let jobs: Vec<Job> = self.job.take().into_iter().chain(self.probe.take()).collect();
        for j in &jobs {
            j.cancel.cancel();
        }
        jobs.iter().all(|j| j.done.recv_timeout(end.saturating_duration_since(Instant::now())).is_ok())
    }
}

impl Drop for Assistant {
    fn drop(&mut self) {
        self.shutdown(Duration::from_secs(2));
    }
}
