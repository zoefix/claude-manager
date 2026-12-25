//! What one connection (one Claude Code session) keeps between tool calls.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::build_slots::BuildSlots;
use crate::imaging::Shots;
use crate::lease::InputLease;
use crate::ledger::Ledger;
use crate::platform::{DesktopHandle, ElementRef, Rect};
use crate::shell::{DetachedStore, Jobs, Processes};

/// Element positions remembered for clicking by element.
const MAX_ELEMENTS: usize = 8000;
/// How long what the connection started may take to stop politely when it ends. Shorter than
/// the daemon waits for this program, at a normal stop and when it clears up after a crash.
const STOP_GRACE: Duration = Duration::from_secs(2);

pub(crate) struct Context {
    pub(crate) desktop: DesktopHandle,
    /// Where commands run unless told otherwise.
    pub(crate) folder: PathBuf,
    pub(crate) account: Option<String>,
    pub(crate) processes: Processes,
    pub(crate) jobs: Jobs,
    shots: Mutex<Shots>,
    /// Each element's bounds and the process it belongs to, when known.
    elements: Mutex<HashMap<ElementRef, (Rect, Option<u32>)>>,
    /// Pointer and keyboard actions run one at a time, never interleaved.
    pub(crate) input: tokio::sync::Mutex<()>,
    /// Shared with the other accounts' control programs; `None` when the daemon gave none.
    pub(crate) input_lease: Option<InputLease>,
    /// Shared like the lease: builds take turns across every account.
    pub(crate) build_slots: Option<BuildSlots>,
}

impl Context {
    pub(crate) fn new(
        desktop: DesktopHandle,
        folder: PathBuf,
        account: Option<String>,
        state: Option<PathBuf>,
    ) -> Self {
        let processes = Processes::default();
        Self {
            desktop,
            folder,
            account,
            jobs: Jobs::new(processes.clone(), state.map(DetachedStore::new)),
            processes,
            shots: Mutex::default(),
            elements: Mutex::default(),
            input: tokio::sync::Mutex::new(()),
            input_lease: None,
            build_slots: None,
        }
    }

    pub(crate) fn with_input_lease(mut self, lease: Option<InputLease>) -> Self {
        self.input_lease = lease;
        self
    }

    pub(crate) fn with_build_slots(mut self, slots: Option<BuildSlots>) -> Self {
        self.build_slots = slots;
        self
    }

    /// Records every command for the daemon.
    pub(crate) fn with_records(self, ledger: Option<Ledger>) -> Self {
        if let Some(ledger) = ledger {
            self.processes.record_into(Arc::new(ledger));
        }
        self
    }

    pub(crate) fn shots(&self) -> MutexGuard<'_, Shots> {
        self.shots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Remembers elements of the process `owner`.
    pub(crate) fn remember_elements(
        &self,
        seen: impl IntoIterator<Item = (ElementRef, Rect)>,
        owner: Option<u32>,
    ) {
        let mut elements = self.elements.lock().unwrap_or_else(PoisonError::into_inner);
        for (element, bounds) in seen {
            if elements.len() >= MAX_ELEMENTS {
                elements.clear();
            }
            elements.insert(element, (bounds, owner));
        }
    }

    pub(crate) fn element_bounds(&self, element: ElementRef) -> Option<Rect> {
        self.element(element).map(|(bounds, _)| bounds)
    }

    pub(crate) fn element_owner(&self, element: ElementRef) -> Option<u32> {
        self.element(element).and_then(|(_, owner)| owner)
    }

    fn element(&self, element: ElementRef) -> Option<(Rect, Option<u32>)> {
        self.elements
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&element)
            .copied()
    }

    /// The session is over: a build still waiting for its turn never starts.
    pub(crate) fn leave_line(&self) {
        if let Some(slots) = &self.build_slots {
            slots.close();
        }
    }

    /// Stops what this connection started that should not outlive it, politely first.
    pub(crate) async fn finish(&self) {
        self.processes.shutdown(STOP_GRACE).await;
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }
}
