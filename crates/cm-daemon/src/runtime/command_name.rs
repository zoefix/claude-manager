//! What a running account goes by in errors: it changes when Claude comes or goes, while the
//! tasks that follow its Linux live on.

use std::sync::{Arc, Mutex, PoisonError};

use cm_model::Instance;

/// The account's [`Instance::command`], the same for everybody who holds it.
#[derive(Clone)]
pub(crate) struct CommandName(Arc<Mutex<String>>);

impl CommandName {
    pub(crate) fn of(instance: &Instance) -> Self {
        Self(Arc::new(Mutex::new(instance.command())))
    }

    pub(crate) fn get(&self) -> String {
        self.lock().clone()
    }

    pub(crate) fn follow(&self, instance: &Instance) {
        *self.lock() = instance.command();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
impl From<&str> for CommandName {
    fn from(command: &str) -> Self {
        Self(Arc::new(Mutex::new(command.to_owned())))
    }
}
