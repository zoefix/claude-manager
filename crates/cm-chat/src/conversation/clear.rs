//! `/clear`: the same `claude` goes on as a new conversation under a new session id, which the CLI
//! reports with the next turn. Until then a successor takes what is live (the queue, the modes,
//! what still runs) and every input; once named, this log ends with `Cleared {next}` and the
//! successor, whose own log holds what happened since, is handed out (`protocol.md`, 已決定 3).

use cm_chat_proto::{ChatEventBody, ChatRef};

use super::controls::Controls;
use super::input::{Fact, Input};
use super::items::Items;
use super::log::Log;
use super::{Conversation, Effects, Phase, Shown, status};

impl Conversation {
    pub(super) fn begin_successor(&mut self) {
        // The CLI took `/clear` or started another session: no menu holds its keys.
        self.menu_gone();
        self.close_block();
        self.flush_text();
        self.desktop_revision += 1;
        if !self.is_named {
            // Nobody has seen this conversation yet: it starts over in place.
            self.items = Items::default();
            self.log = Log::new(self.log.epoch().to_owned());
            self.tasks.keep_running();
            self.desktop.cleared();
            self.turn.is_running = false;
            self.title.clear();
            self.out.events.clear();
            self.announce();
            return;
        }
        self.successors += 1;
        let epoch = format!("{}-{}", self.log.epoch(), self.successors);
        let mut tasks = std::mem::take(&mut self.tasks);
        tasks.keep_running();
        let mut desktop = std::mem::take(&mut self.desktop);
        desktop.cleared();
        let mut turn = std::mem::take(&mut self.turn);
        turn.is_running = false;
        let mut successor = Conversation {
            chat: ChatRef {
                instance: self.chat.instance,
                session: String::new(),
            },
            is_named: false,
            has_hello: true,
            alias: Some(self.chat.clone()),
            request_prefix: self.request_prefix.clone(),
            launched_mode: self.launched_mode,
            launched_model: self.launched_model.clone(),
            launched_effort: self.launched_effort.clone(),
            is_resumed: self.is_resumed,
            reads_models: self.reads_models,
            // A new session: its record starts now.
            has_past: false,
            now: self.now,
            out: Default::default(),
            log: Log::new(epoch),
            unnumbered: None,
            shown: Shown {
                status: status::initial(),
                controls: Default::default(),
                queue: Vec::new(),
            },
            items: Items::default(),
            open_block: None,
            tasks,
            queue: std::mem::take(&mut self.queue),
            person: self.person,
            reach: std::mem::take(&mut self.reach),
            delivery: std::mem::take(&mut self.delivery),
            controls: std::mem::replace(&mut self.controls, Controls::new(self.launched_mode)),
            turn,
            phase: self.phase,
            attention: self.attention.take(),
            is_dialog_waiting: std::mem::take(&mut self.is_dialog_waiting),
            menu: None,
            menu_resend: self.menu_resend.take(),
            plan_follow: self.plan_follow.take(),
            model_read: std::mem::take(&mut self.model_read),
            desktop,
            desktop_revision: 0,
            switches: std::mem::take(&mut self.switches),
            relaunch: self.relaunch.take(),
            keys: Default::default(),
            desktop_keys: Default::default(),
            timers: std::mem::take(&mut self.timers),
            last_line: self.last_line,
            next_id: self.next_id,
            next_request: self.next_request,
            successors: 0,
            title: String::new(),
            cwd: self.cwd.clone(),
            worktree: self.worktree.clone(),
            has_announced_worktree: true,
            successor: None,
        };
        successor.announce();
        successor.out.events.clear();
        self.successor = Some(Box::new(successor));
    }

    /// Hands an input to the successor; this log ends once the successor knows its name.
    pub(super) fn forward(&mut self, input: Input) -> Effects {
        let now = self.now;
        let ending = match &input {
            Input::Fact(
                fact @ (Fact::BridgeExited | Fact::ProgramExited { .. } | Fact::AccountStopping),
            ) => Some(fact.clone()),
            _ => None,
        };
        let Some(successor) = self.successor.as_mut() else {
            return self.take_effects();
        };
        let theirs = successor.handle(now, input);
        if let Some(fact) = ending {
            // It never got a name: this conversation is the one the viewers know.
            self.successor = None;
            self.on_fact(fact);
            self.refresh();
            return self.take_effects();
        }
        let is_named = successor.is_named;
        let mut effects = if is_named {
            let next = successor.chat.clone();
            self.phase = Phase::Cleared;
            self.emit(ChatEventBody::Cleared { next });
            let mut effects = self.take_effects();
            effects.successor = self.successor.take();
            effects
        } else {
            self.take_effects()
        };
        effects.requests.extend(theirs.requests);
        effects.reply = theirs.reply;
        effects
    }
}
