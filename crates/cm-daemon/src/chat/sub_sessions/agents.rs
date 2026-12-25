//! Whose agents an account has, as its conversations' tools say it: whom a sub-session can be
//! with, and why one of them takes none now. An account with one agent alone says nothing of it,
//! so that its model reads what it always read. Every agent there is is said the same way.

use cm_chat::wire::BridgeCommand;
use cm_chat_proto::{SubSessionRefusal, Timestamp};
use cm_model::{InstanceId, Provider};
use cm_proto::{CodexSetup, CodexSignIn, CodexStatus};

use crate::chat::archive::Archive;

/// One of an account's agents, as far as the daemon knows now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Agent {
    pub(crate) provider: Provider,
    /// Why no sub-session can be with it now; none where one can.
    pub(crate) problem: Option<SubSessionRefusal>,
    /// With `nearLimit`: when it has room again, where that is known.
    pub(crate) resets_at: Option<Timestamp>,
}

/// An agent whose limits in an account are nearly used up, by the line 協作 holds its new tasks
/// at: a conversation with another agent hands it nothing more until it has room again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NearLimit {
    /// When it has room again; none while nobody says.
    pub(crate) resets_at: Option<Timestamp>,
}

impl NearLimit {
    /// With windows past the line that start afresh at `resets`; none where there is no such
    /// window.
    pub(crate) fn of(resets: Vec<Option<Timestamp>>) -> Option<Self> {
        if resets.is_empty() {
            return None;
        }
        // Unknown while one of them is.
        let resets: Option<Vec<Timestamp>> = resets.into_iter().collect();
        Some(Self {
            resets_at: resets.and_then(|resets| resets.into_iter().max()),
        })
    }
}

/// An account's agents, for a conversation with one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Agents {
    /// Whom the conversation itself is with.
    pub(crate) own: Provider,
    pub(crate) all: Vec<Agent>,
}

/// Whether a conversation with `provider` can start in a new git worktree.
pub(crate) fn takes_new_worktree(provider: Provider) -> bool {
    match provider {
        Provider::Claude | Provider::Codex => true,
    }
}

/// Why no conversation can start with a Codex that stands as `status`, as last seen: what was
/// not read yet is no reason, and one that starts finds out.
pub(crate) fn codex_problem(status: &CodexStatus) -> Option<SubSessionRefusal> {
    let is_installed = matches!(status.setup, CodexSetup::Ready | CodexSetup::Unknown);
    if !is_installed {
        return Some(SubSessionRefusal::NotInstalled);
    }
    match status.sign_in {
        CodexSignIn::SignedOut | CodexSignIn::LeftBehind | CodexSignIn::Ended { .. } => {
            Some(SubSessionRefusal::SignedOut)
        }
        CodexSignIn::Unread | CodexSignIn::SignedIn { .. } | CodexSignIn::Unknown => None,
    }
}

/// `one`, `one and two`, or `one, two and three`.
fn listed(names: &[&str], last: &str) -> String {
    match names {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [first @ .., end] => format!("{} {last} {end}", first.join(", ")),
    }
}

/// What stands in the way of a sub-session with `provider`, in words for the model that wants
/// one; `resets_at`: when the agent has room again.
pub(crate) fn problem_words(
    provider: Provider,
    problem: SubSessionRefusal,
    resets_at: Option<Timestamp>,
) -> Option<String> {
    let name = provider.name();
    Some(match problem {
        SubSessionRefusal::ProviderMissing => format!(
            "This account does not have {name}: the person can add it to the account in Claude \
             Manager."
        ),
        SubSessionRefusal::NotInstalled => format!(
            "{name} is not installed in this account yet, so no sub-session can be with it. It \
             is installed by itself while the account runs; the person sees how far it is in \
             Claude Manager."
        ),
        SubSessionRefusal::SignedOut => format!(
            "{name} is not signed in in this account, so no sub-session can be with it until \
             the person signs in to it in Claude Manager."
        ),
        SubSessionRefusal::ServerFailed => format!(
            "{name} does not start in this account, so no sub-session can be with it now. The \
             person sees why in a conversation with {name} in Claude Manager."
        ),
        SubSessionRefusal::NoWorktree => format!(
            "{name} cannot work in a new git worktree yet. Ask again without worktree, and say \
             in the task which files are its to change."
        ),
        SubSessionRefusal::NearLimit => match resets_at {
            Some(at) => format!(
                "{name} has nearly used up its limits in this account and has room again at \
                 {at}. Do not ask again before that: work on here, or ask the person."
            ),
            None => format!(
                "{name} has nearly used up its limits in this account. Do not ask again now: \
                 work on here, or ask the person."
            ),
        },
        _ => return None,
    })
}

/// What a conversation with `own`, near its own limits, is told instead of handing its words on to
/// another agent.
pub(crate) fn own_limit_words(own: Provider, limit: NearLimit) -> String {
    let again = match limit.resets_at {
        Some(at) => format!(" and has room again at {at}"),
        None => String::new(),
    };
    format!(
        "{}, which this conversation is with, has nearly used up its limits in this account{again}. \
         The message was not sent. Do not send it again now: end your turn and say how things \
         stand. Once the person writes here, you can send it.",
        own.name()
    )
}

/// Where the words of a tool may be older than how things stand.
const NOW_WORDS: &str = "list_sessions says how each stands now.";

impl Agents {
    /// Those of `instance`, for a conversation of its with `own`. That one runs, so nothing is
    /// said to be in its way; and nothing of limits, which come and go while a tool's words stay.
    pub(crate) async fn of(archive: &dyn Archive, instance: InstanceId, own: Provider) -> Self {
        let providers = archive.providers(instance).await;
        let agent = |provider: Provider| Agent {
            provider,
            problem: (provider != own)
                .then(|| archive.agent_problem(instance, provider))
                .flatten(),
            resets_at: None,
        };
        Self {
            own,
            all: providers.into_iter().map(agent).collect(),
        }
    }

    /// With which of the others has nearly used up its limits now.
    pub(crate) fn with_limits(mut self, archive: &dyn Archive, instance: InstanceId) -> Self {
        let own = self.own;
        let others = self.all.iter_mut();
        for agent in others.filter(|agent| agent.provider != own && agent.problem.is_none()) {
            if let Some(NearLimit { resets_at }) =
                archive.near_limit(instance, agent.provider, None)
            {
                agent.problem = Some(SubSessionRefusal::NearLimit);
                agent.resets_at = resets_at;
            }
        }
        self
    }

    /// Whether there is more than one to choose from.
    pub(crate) fn is_choice(&self) -> bool {
        self.all.len() > 1
    }

    /// Which there are and what is in the way of one, as `list_sessions` says it; none where the
    /// account has one alone.
    pub(crate) fn standing(&self) -> Option<String> {
        if !self.is_choice() {
            return None;
        }
        let names: Vec<&str> = self.all.iter().map(|agent| agent.provider.name()).collect();
        let mut said = vec![format!("This account has {}.", listed(&names, "and"))];
        said.extend(self.all.iter().filter_map(|agent| {
            agent
                .problem
                .and_then(|problem| problem_words(agent.provider, problem, agent.resets_at))
        }));
        Some(said.join(" "))
    }

    /// What the tool that starts sub-sessions says of them; none where there is one alone.
    pub(crate) fn about(&self) -> Option<String> {
        let mut said = vec![self.standing()?];
        if self.all.iter().any(|agent| agent.problem.is_some()) {
            said.push(NOW_WORDS.to_owned());
        }
        said.push(format!(
            "A sub-session is with {}, as this conversation is, unless agent names another; one \
             with another starts on that agent's own default model, and has its own tools and \
             memory. Your words to it are not the person's: what needs their approval there, they \
             give there. When it is to change files, start it with worktree: true, so that the \
             two of you never change the same files at once.",
            self.own.name()
        ));
        let without: Vec<&str> = self
            .all
            .iter()
            .filter(|agent| !takes_new_worktree(agent.provider))
            .map(|agent| agent.provider.name())
            .collect();
        if !without.is_empty() {
            said.push(format!(
                "{} cannot work in a new worktree yet: leave worktree out, and say in the task \
                 which files are its to change.",
                listed(&without, "and")
            ));
        }
        Some(said.join(" "))
    }

    /// What the plugin of a conversation with Claude is told of them, for its own tools to say;
    /// nothing where the account has one alone.
    pub(crate) fn command(&self) -> Option<BridgeCommand> {
        Some(BridgeCommand::SessionAgents {
            agents: self.words(),
            about: self.about()?,
        })
    }

    /// Each one's word, which `start_session` takes as `agent`.
    pub(crate) fn words(&self) -> Vec<String> {
        let words = self.all.iter().map(|agent| agent.provider.as_str());
        words.map(str::to_owned).collect()
    }
}

/// Tells a plugin that heard of a choice before that there is none any more.
pub(crate) fn no_choice() -> BridgeCommand {
    BridgeCommand::SessionAgents {
        agents: Vec::new(),
        about: String::new(),
    }
}

#[cfg(test)]
#[path = "agents_tests.rs"]
mod tests;
