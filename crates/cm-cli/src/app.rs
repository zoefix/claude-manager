//! What every command shares: the daemon connection and the interface language.

use std::path::Path;

use cm_client::{Client, ConnectOptions};
use cm_proto::method::{self, Unary};
use cm_proto::{ApiError, ClientKind};

use crate::i18n::{Texts, system_language};

/// Exit status for problems in Claude Manager itself rather than in the program a session ran.
pub(crate) const MANAGER_ERROR: i32 = 125;

#[derive(Debug)]
pub(crate) enum Failure {
    /// An error with a protocol code, shown from the shared error catalog.
    Api(ApiError),
    /// A message the command line tool wrote itself, already in the user's language.
    Message(String),
    /// Exit quietly with this status; anything worth saying was said.
    Exit(i32),
}

impl From<ApiError> for Failure {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}

pub(crate) struct App {
    options: ConnectOptions,
    texts: Texts,
    client: Option<Client>,
}

impl App {
    pub(crate) fn new() -> Result<Self, Failure> {
        let texts = Texts::new(system_language());
        let options = ConnectOptions::from_env(ClientKind::Cli)?;
        Ok(Self {
            options,
            texts,
            client: None,
        })
    }

    pub(crate) fn texts(&self) -> Texts {
        self.texts
    }

    pub(crate) fn options(&self) -> &ConnectOptions {
        &self.options
    }

    /// Options that never start a daemon, for commands that only make sense with one running.
    pub(crate) fn options_without_start(&self) -> ConnectOptions {
        ConnectOptions {
            daemon_program: None,
            ..self.options.clone()
        }
    }

    /// Switches to the language the daemon reported.
    pub(crate) fn use_language(&mut self, language: cm_model::Language) {
        self.texts = Texts::new(language);
    }

    /// Connects on first use, starting the daemon if needed.
    pub(crate) async fn client(&mut self) -> Result<&Client, Failure> {
        if self.client.is_none() {
            let client = Client::connect(&self.options).await?;
            self.texts = Texts::new(client.welcome().language);
            // An outdated daemon that ran no account was already replaced while connecting.
            if client.welcome().outdated {
                crate::output::print_hint(self.texts.get("daemon.outdated"));
            }
            self.client = Some(client);
        }
        self.client
            .as_ref()
            .ok_or_else(|| Failure::Api(ApiError::disconnected()))
    }

    pub(crate) async fn call<M: Unary>(&mut self, params: M::Params) -> Result<M::Output, Failure> {
        let client = self.client().await?;
        Ok(client.call::<M>(params).await?)
    }

    /// What to call the manager command in hints: the name this program was started as, or,
    /// from an account's shortcut, the name the commands were installed under.
    pub(crate) async fn manager_command(&mut self) -> String {
        if let Some(name) = invoked_manager_name() {
            return name;
        }
        match self.call::<method::PrefsGet>(()).await {
            Ok(preferences) => preferences
                .shortcuts
                .map_or("cm", |shortcuts| shortcuts.name_for_cm.as_str())
                .to_owned(),
            Err(_) => "cm".to_owned(),
        }
    }
}

/// `cm` or `claude-manager` when this program was started under one of those names.
pub(crate) fn invoked_manager_name() -> Option<String> {
    let program = std::env::args_os().next()?;
    let name = Path::new(&program).file_name()?.to_str()?;
    matches!(name, "cm" | "claude-manager").then(|| name.to_owned())
}
