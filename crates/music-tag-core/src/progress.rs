//! Per-request item progress. A nested save must not reset its containing batch.
//! Unknown totals stay indeterminate; no elapsed-time based percentages are used.
use serde::Serialize;
use std::{
    cell::RefCell,
    sync::{Arc, Mutex},
};

#[derive(Clone, Default, Serialize)]
pub struct Snapshot {
    pub command: String,
    pub phase: String,
    pub completed: usize,
    pub total: Option<usize>,
    pub current: Option<String>,
}

#[derive(Default)]
struct State {
    snapshot: Snapshot,
    depth: usize,
}

#[derive(Clone, Default)]
pub struct Progress(Arc<Mutex<State>>);

thread_local! {
    static CURRENT: RefCell<Option<Progress>> = const { RefCell::new(None) };
}

impl Progress {
    pub fn new(command: &str) -> Self {
        let progress = Self::default();
        if let Ok(mut state) = progress.0.lock() {
            state.snapshot.command = command.into();
            state.snapshot.phase = command.into();
        }
        progress
    }

    pub fn snapshot(&self) -> Snapshot {
        self.0
            .lock()
            .map(|s| s.snapshot.clone())
            .unwrap_or_default()
    }

    pub fn enter(&self) -> Context {
        let previous = CURRENT.with(|slot| slot.replace(Some(self.clone())));
        Context(previous)
    }

    pub fn current() -> Option<Self> {
        CURRENT.with(|slot| slot.borrow().clone())
    }
}

pub struct Context(Option<Progress>);
impl Drop for Context {
    fn drop(&mut self) {
        CURRENT.with(|slot| {
            slot.replace(self.0.take());
        });
    }
}

pub struct Scope {
    progress: Option<Progress>,
    owns: bool,
}

impl Scope {
    pub fn new(phase: &str, total: Option<usize>) -> Self {
        let progress = Progress::current();
        let owns = progress.as_ref().is_some_and(|p| {
            let Ok(mut state) = p.0.lock() else {
                return false;
            };
            let owns = state.depth == 0;
            state.depth += 1;
            if owns {
                state.snapshot.phase = phase.into();
                state.snapshot.completed = 0;
                state.snapshot.total = total;
                state.snapshot.current = None;
            }
            owns
        });
        Self { progress, owns }
    }

    pub fn item(&self, path: impl AsRef<str>) -> Item {
        let progress = self.progress.as_ref().filter(|_| self.owns).cloned();
        if let Some(p) = &progress {
            if let Ok(mut state) = p.0.lock() {
                state.snapshot.current = Some(path.as_ref().into());
            }
        }
        Item(progress)
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(p) = &self.progress {
            if let Ok(mut state) = p.0.lock() {
                state.depth = state.depth.saturating_sub(1);
                if self.owns {
                    state.snapshot.current = None;
                }
            }
        }
    }
}

pub struct Item(Option<Progress>);
impl Drop for Item {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            if let Ok(mut state) = p.0.lock() {
                state.snapshot.completed += 1;
                state.snapshot.current = None;
            }
        }
    }
}
