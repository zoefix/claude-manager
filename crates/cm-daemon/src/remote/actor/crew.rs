//! Notifications of 協作 as the subsystem's task sends them (remote.md, 協作的通知): the crew's
//! news goes through its policy, and each phone that may hear of one gets it at the pace's rate,
//! as things stand when it goes. A phone that shows the task or the goal is not told of it, and
//! 駕駛員's answer waits for the person to look away from the computer, as any finished turn does.

use std::sync::Arc;

use cm_chat_proto::ChatRef;
use cm_remote::api::{NotificationKind, PhoneCapability};
use cm_remote::{PushMessage, PushMessageKind, PushTarget, PushTrigger};
use jiff::Timestamp;
use tokio::time::Instant;

use super::push_prefs::prefs_of;
use super::{Actor, Internal};
use crate::remote::push::crew::{News, Subject};
use crate::remote::push::crew_said::{chat_of, is_member, said_of, standing, trigger_of};
use crate::remote::push::send::{
    FINISHED_TTL, NEEDS_YOU_TTL, OutgoingPush, PushKind, WITHDRAW_TTL,
};
use crate::remote::push::{CrewPending, Held, collapse, crew_words};
use crate::remote::secrets::PhoneId;

impl Actor {
    pub(super) fn on_crew_news(&mut self, news: News) {
        let now = Instant::now();
        if let News::Told(told) = news {
            self.pushes.crew.restore(told);
            self.seed_crew();
            self.keep_crew_told();
            return;
        }
        self.seed_crew();
        match news {
            News::Told(_) => {}
            News::Task(task) => {
                let settled = self.pushes.crew.task(&task, now);
                settled
                    .into_iter()
                    .for_each(|subject| self.withdraw_crew(subject, now));
            }
            News::Goal(goal) => {
                for subject in self.pushes.crew.goal(&goal, now) {
                    self.withdraw_crew(subject, now);
                }
            }
            News::Workers(workers) => {
                for subject in self.pushes.crew.workers(&workers, now) {
                    self.withdraw_crew(subject, now);
                }
            }
            News::ProjectRemoved(project) => {
                for subject in self.pushes.crew.project_removed(&project) {
                    self.withdraw_crew(subject, now);
                }
            }
            News::Lineup(lineup) => {
                if let Some(subject) = self.pushes.crew.lineup(&lineup, now) {
                    self.withdraw_crew(subject, now);
                }
            }
            News::Inbox(inbox) => {
                for subject in self.pushes.crew.inbox(&inbox, now) {
                    self.withdraw_crew(subject, now);
                }
            }
            News::Alert(alert) => self.pushes.crew.alert(alert, now),
            News::Answered(goal) => {
                let goal = self
                    .shared
                    .crews
                    .view()
                    .and_then(|view| view.crew.goal_view(&goal));
                if let Ok(goal) = goal {
                    self.pushes.crew.answered(&goal.id, &goal.project, now);
                }
            }
            News::Lagged => self.look_at_crew(now),
        }
        self.keep_crew_told();
        self.poke_live();
    }

    fn keep_crew_told(&mut self) {
        if let Some(told) = self.pushes.crew.take_told() {
            let _ = self.crew_told.send(told);
        }
    }

    /// How the crew stood as the daemon started, once it was read.
    fn seed_crew(&mut self) {
        if self.pushes.crew.is_seeded() {
            return;
        }
        if let Ok(view) = self.shared.crews.view() {
            let (tasks, goals) = standing(&view);
            self.pushes.crew.seed(&tasks, &goals);
        }
    }

    /// Events were missed: everything is looked at as it is.
    fn look_at_crew(&mut self, now: Instant) {
        let Ok(view) = self.shared.crews.view() else {
            return;
        };
        let (tasks, goals) = standing(&view);
        for subject in self.pushes.crew.missed(&tasks, &goals, now) {
            self.withdraw_crew(subject, now);
        }
    }

    /// The person saw a conversation of 協作's: 駕駛員's answer, when it is a goal's.
    pub(super) fn on_crew_seen(&mut self, chat: &ChatRef) {
        let Ok(view) = self.shared.crews.view() else {
            return;
        };
        if let Some(goal) = view.crew.goal_of_session(&chat.session) {
            self.withdraw_crew(Subject::Reply(goal), Instant::now());
        }
    }

    pub(super) fn tick_crew(&mut self, now: Instant) {
        for subject in self.pushes.crew.due(now) {
            self.notify_crew(&subject, now);
        }
        self.keep_crew_told();
    }

    fn crew_tag(&self, subject: &Subject) -> Option<String> {
        let pairings = self.pairings()?;
        Some(collapse::collapse_tag(
            pairings.collapse_salt.as_slice(),
            &pairings.computer_id,
            &subject.id(),
        ))
    }

    /// Whether a phone shows what `subject` is about in the foreground.
    fn is_crew_shown(&self, subject: &Subject, chat: Option<&ChatRef>) -> bool {
        self.peers.iter().any(|(phone, peer)| {
            if !peer.is_connected() {
                return false;
            }
            let shown = self.shared.notes.visible(*phone);
            let is_chat = chat.is_some_and(|chat| {
                shown
                    .chat
                    .as_ref()
                    .is_some_and(|shown| shown.session == chat.session)
            });
            is_chat
                || match subject {
                    Subject::Task(id) => shown.task.as_ref() == Some(id),
                    Subject::Goal(id)
                    | Subject::Reply(id)
                    | Subject::Decision(id)
                    | Subject::Thread(id) => shown.goal.as_ref() == Some(id),
                    Subject::Worker(_) | Subject::Alert(_) => false,
                }
        })
    }

    fn notify_crew(&mut self, subject: &Subject, now: Instant) {
        let Ok(view) = self.shared.crews.view() else {
            return;
        };
        let chat = chat_of(&view, subject);
        if self.is_crew_shown(subject, chat.as_ref()) {
            return;
        }
        let is_held_back = match subject {
            Subject::Worker(worker) => !is_member(&view, worker),
            // What a turn came to waits for the person to look away; what needs them does not.
            Subject::Reply(_) => chat.as_ref().is_none_or(|chat| self.desk.is_watching(chat)),
            Subject::Task(_)
            | Subject::Goal(_)
            | Subject::Decision(_)
            | Subject::Thread(_)
            | Subject::Alert(_) => false,
        };
        if is_held_back {
            return;
        }
        let Some(tag) = self.crew_tag(subject) else {
            return;
        };
        for phone in self.push_phones() {
            if !self.wants_crew(phone, subject) {
                continue;
            }
            let held = Held::Crew(CrewPending {
                subject: subject.clone(),
                is_withdrawal: false,
            });
            if let Some(Held::Crew(pending)) =
                self.pushes.throttle.offer(phone, tag.clone(), held, now)
            {
                self.push_crew_soon(phone, pending);
            }
        }
    }

    fn wants_crew(&self, phone: PhoneId, subject: &Subject) -> bool {
        let kind = match subject {
            Subject::Reply(_) => NotificationKind::Finished,
            _ => NotificationKind::NeedsYou,
        };
        let Some(row) = self.rows.get(&phone) else {
            return false;
        };
        let prefs = self
            .shared
            .notes
            .prefs(phone)
            .unwrap_or_else(|| prefs_of(row));
        prefs.wants(kind) && self.capabilities(phone).contains(PhoneCapability::View)
    }

    /// Takes down what went out about `subject`, from the phones it went to only.
    fn withdraw_crew(&mut self, subject: Subject, now: Instant) {
        let Some(tag) = self.crew_tag(&subject) else {
            return;
        };
        let delivered = self.pushes.delivered.get(&tag).cloned().unwrap_or_default();
        let phones: Vec<PhoneId> = self.rows.keys().copied().collect();
        for phone in phones {
            let has_push = self
                .rows
                .get(&phone)
                .is_some_and(|row| row.push_state != super::push::UNREGISTERED);
            if !delivered.contains(&phone) || !has_push {
                self.pushes.throttle.drop_held(phone, &tag);
                continue;
            }
            let held = Held::Crew(CrewPending {
                subject: subject.clone(),
                is_withdrawal: true,
            });
            if let Some(Held::Crew(pending)) =
                self.pushes.throttle.offer(phone, tag.clone(), held, now)
            {
                self.push_crew_soon(phone, pending);
            }
        }
    }

    /// 駕駛員's answer is read where its conversation stands now; the rest is known here.
    pub(super) fn push_crew_soon(&mut self, phone: PhoneId, pending: CrewPending) {
        let Subject::Reply(goal) = &pending.subject else {
            self.push_crew(phone, &pending, None);
            return;
        };
        let chat = self
            .shared
            .crews
            .view()
            .ok()
            .and_then(|view| view.crew.goal_view(goal).ok())
            .and_then(|goal| goal.chat);
        let Some(chat) = chat.filter(|_| !pending.is_withdrawal) else {
            self.push_crew(phone, &pending, None);
            return;
        };
        let chats = Arc::clone(&self.shared.chats);
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let Some(state) = chats.current(&chat).await else {
                return;
            };
            let is_idle = state.status.state == cm_chat_proto::ConversationState::Idle;
            // Seen already; a turn after it begins as seen, whoever saw the one before.
            if is_idle && !state.status.is_unseen {
                return;
            }
            let _ = internal.send(Internal::CrewStood {
                phone,
                pending,
                line: state.last_line,
            });
        });
    }

    /// Builds, seals and sends one notification to `phone`, as things stand now.
    pub(super) fn push_crew(&mut self, phone: PhoneId, pending: &CrewPending, line: Option<&str>) {
        let Some(tag) = self.crew_tag(&pending.subject) else {
            return;
        };
        let was_delivered = self
            .pushes
            .delivered
            .get(&tag)
            .is_some_and(|phones| phones.contains(&phone));
        let said = match (pending.is_withdrawal, self.shared.crews.view()) {
            (false, Ok(view)) => said_of(&view, &pending.subject, line),
            _ => None,
        };
        if said.is_none() && !was_delivered {
            return;
        }
        let (Some(row), Some(pairings)) = (self.rows.get(&phone), self.pairings()) else {
            return;
        };
        let Some(keys) = pairings.phones.get(&phone) else {
            return;
        };
        let prefs = self
            .shared
            .notes
            .prefs(phone)
            .unwrap_or_else(|| prefs_of(row));
        let capabilities = self.capabilities(phone);
        let trigger = said.as_ref().map_or(PushTrigger::Withdraw, |said| {
            trigger_of(&pending.subject, said, &prefs.language)
        });
        let alert_title = said.as_ref().and_then(|said| {
            said.alert
                .map(|alert| crew_words::alert_title(alert, &prefs.language, &said.title))
        });
        let title = said.as_ref().map_or("", |said| said.title.as_str());
        let whose = said.as_ref().map(|said| said.whose).unwrap_or_default();
        let target = PushTarget {
            computer: pairings.computer_id,
            account: whose.account,
            conversation: None,
            provider: self.provider_for(phone, whose.provider),
            title: alert_title.as_deref().unwrap_or(title),
            collapse_tag: &tag,
            created_at_millis: u64::try_from(Timestamp::now().as_millisecond()).unwrap_or_default(),
            capabilities: &capabilities,
        };
        let computer = self.shared.machine.name();
        let own = said.as_ref().and_then(|said| said.own);
        let agent = said.as_ref().and_then(|said| said.agent);
        let built = PushMessage::build(trigger, &target, &prefs, |message, language| {
            crew_words::fallback(message, language, &computer, own, agent)
        });
        let message = match built {
            Ok(Some(message)) => message,
            Ok(None) => return,
            Err(error) => {
                tracing::warn!(%error, "a notification of the crew could not be built");
                return;
            }
        };
        let sealed = match message.seal(keys.push.current()) {
            Ok(sealed) => sealed,
            Err(error) => {
                tracing::warn!(%error, "a notification of the crew could not be sealed");
                return;
            }
        };
        let (kind, ttl) = match message.kind {
            PushMessageKind::Withdraw => (PushKind::Dismiss, WITHDRAW_TTL),
            PushMessageKind::CrewReply => (PushKind::Alert, FINISHED_TTL),
            _ => (PushKind::Alert, NEEDS_YOU_TTL),
        };
        let outgoing =
            OutgoingPush::new(keys.device, kind, message.collapse_id.clone(), sealed, ttl);
        self.live.cards.record(phone, tag.clone(), message.clone());
        self.poke_live();
        self.post_push(phone, tag, outgoing, message.kind);
    }
}
