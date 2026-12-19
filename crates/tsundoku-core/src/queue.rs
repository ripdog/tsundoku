//! A persistent queue that runs jobs one at a time.
//!
//! Entries survive restarts: the queue is saved to a SQLite file after every
//! change. A job that was running when the app quit starts again from the
//! top, which is cheap because jobs skip work already in the library.
//!
//! Finished jobs are kept for good (until removed), but only in the file: see
//! [`JobQueue::finished`].

mod store;

use crate::config::Config;
use crate::error::ConfigError;
use crate::job::status::JobStatus;
use crate::job::{self, JobController, JobError, JobEvent, JobSpec};
use crate::llm::ProblemKind;
use crate::progress::Reporter;
use crate::scrapers::ScraperRegistry;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use store::QueueStore;
use thiserror::Error;
use tokio::sync::Notify;
use tsundoku_store::SharedLibrary;

/// Identifies a queue entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct QueueId(pub u64);

/// Where an entry is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EntryState {
    /// Will run when the jobs ahead of it are done.
    Waiting,
    /// Put on hold; will not run until resumed.
    Held,
    /// Running.
    Running,
    /// Running, but paused at a chapter boundary.
    Paused,
    /// Running, waiting for the user to review names.
    NeedsReview,
    /// Finished successfully.
    Done,
    /// Stopped with an error.
    Failed,
    /// Cancelled by the user.
    Cancelled,
}

impl EntryState {
    /// Whether the job is running (possibly paused or awaiting review).
    pub fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::Paused | Self::NeedsReview)
    }

    /// Whether the entry is finished, one way or another.
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

/// One job in the queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueueEntry {
    /// Identifier.
    pub id: QueueId,
    /// What to do.
    pub spec: JobSpec,
    /// Where it is in its life.
    pub state: EntryState,
    /// The novel's original title, once known.
    #[serde(default)]
    pub title: Option<String>,
    /// The novel's address, as the library keeps it, once known. The job may have
    /// been given another form of it.
    #[serde(default)]
    pub novel_url: Option<String>,
    /// The novel's English title, once known.
    #[serde(default)]
    pub translated_title: Option<String>,
    /// Problems met so far (retries, refusals and the like), by kind. Kept
    /// across restarts; cleared when the job is retried.
    #[serde(default)]
    pub problems: BTreeMap<ProblemKind, u32>,
    /// Why it failed.
    #[serde(default)]
    pub error: Option<String>,
    /// Chapters downloaded or loaded, once done.
    #[serde(default)]
    pub chapters_downloaded: usize,
    /// Chapters translated, once done.
    #[serde(default)]
    pub chapters_translated: usize,
    /// Live progress while active (not saved).
    #[serde(skip)]
    pub status: JobStatus,
}

impl QueueEntry {
    /// Whether the job is for the novel at `url`.
    pub fn is_for(&self, url: &str) -> bool {
        let same = |other: &str| other.trim_end_matches('/') == url.trim_end_matches('/');
        same(&self.spec.url) || self.novel_url.as_deref().is_some_and(same)
    }

    /// Whether the job is running, or waiting its turn, and so will get somewhere
    /// without the user resuming it.
    pub fn is_under_way(&self) -> bool {
        matches!(
            self.state,
            EntryState::Waiting | EntryState::Running | EntryState::NeedsReview
        )
    }

    /// Makes a finished entry ready to run again.
    fn restart(&mut self) {
        self.state = EntryState::Waiting;
        self.error = None;
        self.problems.clear();
        self.status = JobStatus::default();
    }
}

/// Something changed in the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum QueueEvent {
    /// Entries were added, removed or changed state.
    EntriesChanged,
    /// An active entry's live progress changed.
    Progress(QueueId),
}

/// A point in the order jobs finish in: those finished so far come before it, the rest
/// after. A page that notes one when it opens can keep showing what finishes meanwhile
/// where it was, apart from the jobs that had finished already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinishMark(pub u64);

/// Some of the finished jobs.
#[derive(Debug, Clone, PartialEq)]
pub struct FinishedPage {
    /// How many there are in all.
    pub total: usize,
    /// The ones that finished last, latest first.
    pub entries: Vec<QueueEntry>,
}

/// Why the queue could not be opened, read or changed.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum QueueError {
    /// The saved queue could not be read.
    #[error("Failed to read the job queue from {}", path.display())]
    Load {
        /// The queue file.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// The saved queue is not valid.
    #[error("The job queue in {} is invalid", path.display())]
    Parse {
        /// The queue file.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: serde_json::Error,
    },
    /// The queue's database failed.
    #[error("The job queue's database failed")]
    Storage(#[from] rusqlite::Error),
    /// A saved job could not be read or written.
    #[error("A job in the queue is invalid")]
    Entry(#[source] serde_json::Error),
    /// A newer version of Tsundoku wrote the queue.
    #[error("The job queue was saved by a newer version of Tsundoku; update this one")]
    TooNew,
}

/// Loads the configuration each job runs with, so settings changes apply to the next job.
pub type ConfigLoader = Arc<dyn Fn() -> Result<Config, ConfigError> + Send + Sync>;

/// Builds the scrapers for a job from its configuration.
pub type RegistryFactory = Arc<dyn Fn(&Config) -> ScraperRegistry + Send + Sync>;

/// What a queue needs to run jobs.
#[derive(Clone)]
pub struct QueueSetup {
    /// SQLite file the queue is saved to; `None` keeps it in memory only. When it is
    /// first made, the jobs in a `queue.json` beside it move in.
    pub path: Option<PathBuf>,
    /// The library jobs write to.
    pub library: SharedLibrary,
    /// Loads the configuration for each job.
    pub load_config: ConfigLoader,
    /// Builds the scrapers for each job.
    pub registry: RegistryFactory,
    /// Told about every change.
    pub events: Reporter<QueueEvent>,
}

impl QueueSetup {
    /// A setup using the config file and the built-in scrapers.
    pub fn new(
        path: Option<PathBuf>,
        library: SharedLibrary,
        events: Reporter<QueueEvent>,
    ) -> Self {
        Self {
            path,
            library,
            load_config: Arc::new(Config::load),
            registry: Arc::new(|config: &Config| ScraperRegistry::new(&config.scraping)),
            events,
        }
    }
}

/// A queue of jobs, run one at a time. Cheap to clone.
#[derive(Clone)]
pub struct JobQueue {
    shared: Arc<Shared>,
}

struct Shared {
    setup: QueueSetup,
    data: Mutex<Data>,
    wake: Notify,
}

struct Data {
    /// The unfinished entries, in queue order, which is the order of their ids.
    entries: Vec<QueueEntry>,
    store: QueueStore,
    /// Everything that finished since the queue opened comes after this.
    opened: FinishMark,
    controller: Option<(QueueId, JobController)>,
}

impl Data {
    /// Adds a waiting entry at the end.
    fn push(&mut self, spec: JobSpec) -> QueueId {
        let id = self.store.new_id();
        self.entries.push(QueueEntry {
            id,
            spec,
            state: EntryState::Waiting,
            title: None,
            novel_url: None,
            translated_title: None,
            problems: BTreeMap::new(),
            error: None,
            chapters_downloaded: 0,
            chapters_translated: 0,
            status: JobStatus::default(),
        });
        id
    }

    /// Puts a finished entry back in line, where it was.
    fn requeue(&mut self, mut entry: QueueEntry) {
        entry.restart();
        self.entries.retain(|other| other.id != entry.id);
        let place = self.entries.partition_point(|other| other.id < entry.id);
        self.entries.insert(place, entry);
    }

    fn entry(&mut self, id: QueueId) -> Option<&mut QueueEntry> {
        self.entries.iter_mut().find(|entry| entry.id == id)
    }

    fn controller(&self, id: QueueId) -> Option<&JobController> {
        self.controller
            .as_ref()
            .filter(|(running, _)| *running == id)
            .map(|(_, controller)| controller)
    }
}

impl JobQueue {
    /// Opens the queue, restoring saved entries, and starts running jobs on the
    /// current tokio runtime. Entries that were running start again.
    pub fn open(setup: QueueSetup) -> Result<Self, QueueError> {
        let store = QueueStore::open(setup.path.as_deref())?;
        let mut entries = store.unfinished()?;
        for entry in &mut entries {
            entry.state = match entry.state {
                EntryState::Running | EntryState::NeedsReview => EntryState::Waiting,
                EntryState::Paused => EntryState::Held,
                state => state,
            };
        }

        let shared = Arc::new(Shared {
            setup,
            data: Mutex::new(Data {
                entries,
                opened: store.mark(),
                store,
                controller: None,
            }),
            wake: Notify::new(),
        });
        tokio::spawn(run(Arc::clone(&shared)));
        Ok(Self { shared })
    }

    /// A snapshot of every unfinished entry, in queue order.
    pub fn entries(&self) -> Vec<QueueEntry> {
        self.shared.lock().entries.clone()
    }

    /// The point after every job finished so far.
    pub fn finish_mark(&self) -> FinishMark {
        self.shared.lock().store.mark()
    }

    /// The unfinished entries and those finished after `mark`, in queue order.
    pub fn entries_since(&self, mark: FinishMark) -> Result<Vec<QueueEntry>, QueueError> {
        let data = self.shared.lock();
        let mut entries = data.store.finished_after(mark)?;
        entries.extend(data.entries.iter().cloned());
        entries.sort_by_key(|entry| entry.id);
        Ok(entries)
    }

    /// Up to `limit` of the jobs finished before `mark`, the latest first.
    pub fn finished(&self, mark: FinishMark, limit: usize) -> Result<FinishedPage, QueueError> {
        self.shared.lock().store.finished(mark, limit)
    }

    /// How many jobs failed since the queue opened and were not run again or removed.
    pub fn recent_failures(&self) -> Result<usize, QueueError> {
        let data = self.shared.lock();
        let finished = data.store.finished_after(data.opened)?;
        Ok(finished
            .iter()
            .filter(|entry| entry.state == EntryState::Failed)
            .count())
    }

    /// Adds a job to the end of the queue.
    pub fn enqueue(&self, spec: JobSpec) -> QueueId {
        let id = self.shared.change(|data| data.push(spec));
        self.shared.wake.notify_one();
        id
    }

    /// Makes sure chapter `number` of the novel at `url` gets translated for the
    /// reader. Adds a job with `spec` unless an unfinished one may translate the
    /// chapter already. If such a job failed it is tried again; if the user
    /// cancelled it, it stays cancelled. Returns whether a job was started.
    pub fn ensure_chapter(
        &self,
        url: &str,
        number: u32,
        spec: JobSpec,
    ) -> Result<bool, QueueError> {
        let started = self.shared.change(|data| {
            if data.entries.iter().any(|entry| {
                !entry.state.is_finished() && entry.is_for(url) && entry.spec.may_translate(number)
            }) {
                return Ok::<_, QueueError>(false);
            }
            // The last job for just this chapter says how that try went.
            match data.store.last_finished_with(&spec)? {
                Some(entry) if entry.state == EntryState::Cancelled => return Ok(false),
                Some(entry) if entry.state == EntryState::Failed => data.requeue(entry),
                _ => {
                    data.push(spec);
                }
            }
            Ok(true)
        })?;
        if started {
            self.shared.wake.notify_one();
        }
        Ok(started)
    }

    /// Holds a waiting entry, or pauses a running one at the next chapter boundary.
    pub fn pause(&self, id: QueueId) {
        self.shared.change(|data| {
            let controller = data.controller(id).cloned();
            let Some(entry) = data.entry(id) else { return };
            match entry.state {
                EntryState::Waiting => entry.state = EntryState::Held,
                EntryState::Running | EntryState::NeedsReview => {
                    entry.state = EntryState::Paused;
                    if let Some(controller) = controller {
                        controller.pause();
                    }
                }
                _ => {}
            }
        });
    }

    /// Releases a held entry, or resumes a paused one.
    pub fn resume(&self, id: QueueId) {
        self.shared.change(|data| {
            let controller = data.controller(id).cloned();
            let Some(entry) = data.entry(id) else { return };
            match entry.state {
                EntryState::Held => entry.state = EntryState::Waiting,
                EntryState::Paused => {
                    entry.state = if entry.status.review_file.is_some() {
                        EntryState::NeedsReview
                    } else {
                        EntryState::Running
                    };
                    if let Some(controller) = controller {
                        controller.resume();
                    }
                }
                _ => {}
            }
        });
        self.shared.wake.notify_one();
    }

    /// Cancels an entry. A running job stops promptly; work it saved is kept.
    pub fn cancel(&self, id: QueueId) {
        self.shared.change(|data| {
            if let Some(controller) = data.controller(id) {
                controller.cancel();
                return;
            }
            if let Some(entry) = data.entry(id)
                && !entry.state.is_finished()
            {
                entry.state = EntryState::Cancelled;
            }
        });
    }

    /// Puts a finished entry back in the queue, in its old place.
    pub fn retry(&self, id: QueueId) -> Result<(), QueueError> {
        self.shared.change(|data| {
            let unsaved = data
                .entries
                .iter()
                .find(|entry| entry.id == id && entry.state.is_finished())
                .cloned();
            let entry = match unsaved {
                Some(entry) => Some(entry),
                None => data.store.finished_entry(id)?,
            };
            if let Some(entry) = entry {
                data.requeue(entry);
            }
            Ok::<_, QueueError>(())
        })?;
        self.shared.wake.notify_one();
        Ok(())
    }

    /// Removes an entry that is not running, finished or not.
    pub fn remove(&self, id: QueueId) -> Result<(), QueueError> {
        self.shared.change(|data| {
            data.entries
                .retain(|entry| entry.id != id || entry.state.is_active());
            data.store.remove_finished(id)
        })
    }

    /// Tells a job waiting for a name review that the review file is ready.
    pub fn complete_review(&self, id: QueueId) {
        if let Some(controller) = self.shared.lock().controller(id) {
            controller.complete_name_review();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Applies a change to the entries, saves them, and reports it. Finished entries
    /// leave memory once saved.
    fn change<R>(&self, change: impl FnOnce(&mut Data) -> R) -> R {
        let result = {
            let mut data = self.lock();
            let data = &mut *data;
            let result = change(data);
            // A failed save never stops jobs: everything stays in memory, and the
            // next change saves it.
            if data.store.save(&data.entries).is_ok() {
                data.entries.retain(|entry| !entry.state.is_finished());
            }
            result
        };
        self.setup.events.report(QueueEvent::EntriesChanged);
        result
    }
}

/// Formats an error with its causes, as one line.
pub fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        // Many errors already include their source's message; don't repeat it.
        let cause_text = cause.to_string();
        if !text.ends_with(&cause_text) {
            text.push_str(": ");
            text.push_str(&cause_text);
        }
        source = cause.source();
    }
    text
}

/// Runs waiting entries one at a time, forever.
async fn run(shared: Arc<Shared>) {
    loop {
        let next = shared.change(|data| {
            if data.entries.iter().any(|entry| entry.state.is_active()) {
                return None;
            }
            let entry = data
                .entries
                .iter_mut()
                .find(|entry| entry.state == EntryState::Waiting)?;
            entry.state = EntryState::Running;
            entry.error = None;
            entry.status = JobStatus::default();
            Some((entry.id, entry.spec.clone()))
        });
        let Some((id, spec)) = next else {
            shared.wake.notified().await;
            continue;
        };
        run_entry(&shared, id, spec).await;
    }
}

async fn run_entry(shared: &Arc<Shared>, id: QueueId, spec: JobSpec) {
    let load_config = Arc::clone(&shared.setup.load_config);
    let config = match tokio::task::spawn_blocking(move || load_config()).await {
        Ok(Ok(config)) => config,
        Ok(Err(error)) => {
            finish(shared, id, Err(error_chain(&JobError::Config(error))), 0, 0);
            return;
        }
        Err(error) => {
            finish(
                shared,
                id,
                Err(format!("Failed to load the configuration: {error}")),
                0,
                0,
            );
            return;
        }
    };
    let registry = (shared.setup.registry)(&config);

    let (handle, mut events) = {
        let mut data = shared.lock();
        let Some(state) = data.entry(id).map(|entry| entry.state) else {
            return;
        };
        // Cancelled already, and perhaps put back in line.
        if !state.is_active() {
            return;
        }
        let (handle, events) = job::spawn(config, registry, shared.setup.library.clone(), spec);
        if state == EntryState::Paused {
            handle.pause();
        }
        data.controller = Some((id, handle.controller()));
        (handle, events)
    };

    while let Some(event) = events.recv().await {
        let state_changed = {
            let mut data = shared.lock();
            let paused = data
                .controller(id)
                .is_some_and(|controller| controller.control() == job::JobControl::Pause);
            let Some(entry) = data.entry(id) else {
                continue;
            };
            entry.status.apply(&event);
            let before = entry.state;
            let mut saved = false;
            if let Some(problem) = event.problem() {
                *entry.problems.entry(problem).or_default() += 1;
                saved = true;
            }
            match &event {
                JobEvent::NovelFound { title, url, .. } => {
                    entry.title = Some(title.clone());
                    entry.novel_url = Some(url.clone());
                    saved = true;
                }
                JobEvent::NovelTitleTranslated { title } => {
                    entry.translated_title = Some(title.clone());
                    saved = true;
                }
                JobEvent::NameReviewRequested { .. } if !paused => {
                    entry.state = EntryState::NeedsReview;
                }
                JobEvent::NameReviewAccepted if !paused => entry.state = EntryState::Running,
                _ => {}
            }
            entry.state != before || saved
        };
        if state_changed {
            shared.change(|_| ());
        } else {
            shared.setup.events.report(QueueEvent::Progress(id));
        }
    }

    match handle.wait().await {
        Ok(outcome) => finish(
            shared,
            id,
            Ok(()),
            outcome.chapters_downloaded,
            outcome.chapters_translated,
        ),
        Err(JobError::Cancelled) => {
            shared.change(|data| {
                data.controller = None;
                if let Some(entry) = data.entry(id) {
                    entry.state = EntryState::Cancelled;
                    entry.status.workers.clear();
                }
            });
        }
        Err(error) => finish(shared, id, Err(error_chain(&error)), 0, 0),
    }
}

fn finish(
    shared: &Shared,
    id: QueueId,
    result: Result<(), String>,
    downloaded: usize,
    translated: usize,
) {
    shared.change(|data| {
        data.controller = None;
        let Some(entry) = data.entry(id) else { return };
        entry.status.workers.clear();
        entry.status.review_file = None;
        match result {
            Ok(()) => {
                entry.state = EntryState::Done;
                entry.chapters_downloaded = downloaded;
                entry.chapters_translated = translated;
            }
            Err(error) => {
                entry.state = EntryState::Failed;
                entry.error = Some(error);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("outer: {0}")]
    struct Repeats(#[source] Inner);

    #[derive(Debug, thiserror::Error)]
    #[error("inner")]
    struct Inner;

    #[derive(Debug, thiserror::Error)]
    #[error("outer")]
    struct Adds(#[source] Inner);

    #[test]
    fn error_chain_skips_repeated_sources() {
        assert_eq!(error_chain(&Repeats(Inner)), "outer: inner");
        assert_eq!(error_chain(&Adds(Inner)), "outer: inner");
    }
}
