//! What waits for the person (`crew.inbox`), 駕駛員's questions on its goal, and one day of a
//! project (`crew.digest`), as a phone reads them. A command shows only on the cards that decide
//! on it: a member's request to run one, and a hand-in 駕駛員 waits on.

use cm_chat_proto::limits::cut_chars;
use cm_proto as local;
use cm_remote::api as phone;
use cm_remote::api::limits::{
    CREW_ASK_BYTES, CREW_ASK_OPTION_BYTES, CREW_LINE_BYTES, CREW_QUESTION_BYTES,
    MAX_CREW_ASK_OPTIONS, MAX_CREW_COMMAND_SUMMARY_CHARS,
};

use super::text::Places;
use super::{View, name_of, words};

impl View {
    pub(super) fn ask(&self, ask: &local::CrewAsk, places: &Places) -> phone::CrewAsk {
        let local::CrewAsk {
            id,
            goal,
            task,
            kind,
            text,
            options,
            recommended,
            at,
            urgency,
            due,
            reminded,
        } = ask;
        phone::CrewAsk {
            id: id.clone(),
            goal: goal.clone(),
            task: task.clone(),
            kind: words::ask_kind(*kind),
            text: places.text(text, CREW_ASK_BYTES),
            options: options
                .iter()
                .take(MAX_CREW_ASK_OPTIONS)
                .map(|option| places.line(option, CREW_ASK_OPTION_BYTES))
                .collect(),
            recommended: recommended
                .as_deref()
                .map(|option| places.line(option, CREW_ASK_OPTION_BYTES)),
            at: *at,
            urgency: urgency_of(*urgency),
            due: *due,
            reminded: reminded.map(|reminded| phone::CrewDueReminder {
                stage: words::due_stage(reminded.stage),
                at: reminded.at,
            }),
        }
    }

    /// Places an item of `project` may name: its task's worktree too, while it is open.
    fn places_of_item(&self, project: &str, task: Option<&str>) -> Places {
        let worktree = task
            .and_then(|task| self.crew.open_view(task))
            .and_then(|task| task.worktree);
        self.places_in(project).and_worktree(worktree.as_deref())
    }

    /// What a phone with `crew2` reads of it; a phone with `crew3` reads it whole.
    pub(crate) fn inbox_item(
        &self,
        project: &str,
        item: &local::CrewInboxItem,
    ) -> phone::CrewInboxItem {
        self.shown_to_crew2(self.inbox_item_made(project, item))
    }

    fn inbox_item_made(&self, project: &str, item: &local::CrewInboxItem) -> phone::CrewInboxItem {
        let local::CrewInboxItem {
            key,
            kind,
            goal,
            task,
            title,
            worker,
            text,
            detail,
            options,
            recommended,
            id,
            folder,
            at,
            urgency,
            due,
            summary,
            passed_on,
            script: _,
            rule: _,
        } = item;
        let places = self.places_of_item(project, task.as_deref());
        let most = match kind {
            local::CrewInboxKind::Ask | local::CrewInboxKind::Report => CREW_ASK_BYTES,
            _ => CREW_QUESTION_BYTES,
        };
        let decides = matches!(
            kind,
            local::CrewInboxKind::Approval | local::CrewInboxKind::HandIn
        );
        let is_approval = *kind == local::CrewInboxKind::Approval;
        let kind = words::inbox_kind(*kind);
        phone::CrewInboxItem {
            key: name_of(key),
            // A phone without `crew4` reads a board thread as a kind it does not know.
            kind: if self.crew4 {
                kind
            } else {
                kind.for_crew3_phone()
            },
            goal: goal.clone(),
            task: task.clone(),
            title: title
                .as_deref()
                .map(|title| places.line(title, CREW_LINE_BYTES)),
            worker: worker.as_ref().map(|named| self.worker_name(named)),
            text: text.as_deref().map(|text| places.text(text, most)),
            command: detail
                .as_deref()
                .filter(|_| decides)
                .map(phone::CrewCommandText::of),
            options: options
                .iter()
                .take(MAX_CREW_ASK_OPTIONS)
                .map(|option| places.line(option, CREW_ASK_OPTION_BYTES))
                .collect(),
            recommended: recommended
                .as_deref()
                .map(|option| places.line(option, CREW_ASK_OPTION_BYTES)),
            id: id.clone(),
            folder: folder.as_ref().map(|folder| self.wider(folder)),
            at: *at,
            urgency: urgency_of(*urgency),
            due: *due,
            summary: summary
                .as_deref()
                .filter(|_| is_approval)
                .map(|summary| said_summary(&places, summary)),
            passed_on: passed_on
                .as_ref()
                .filter(|_| is_approval)
                .map(|passed_on| said_passed_on(&places, passed_on)),
        }
    }

    /// A day's page whole; the method pages it.
    /// What a phone with `crew2` reads of it; a phone with `crew3` reads it whole.
    pub(crate) fn digest(&self, digest: &local::CrewDigest) -> phone::CrewDigest {
        self.shown_to_crew2(self.digest_made(digest))
    }

    fn digest_made(&self, digest: &local::CrewDigest) -> phone::CrewDigest {
        let local::CrewDigest {
            project,
            day,
            from,
            to,
            merged,
            returned,
            working,
            waiting,
            boss,
            quota: quotas,
        } = digest;
        let places = self.places_in(project);
        let entries = |entries: &[local::CrewDigestEntry]| {
            entries
                .iter()
                .map(|entry| digest_entry(entry, &places))
                .collect()
        };
        phone::CrewDigest {
            project: project.clone(),
            day: words::day(*day),
            from: *from,
            to: *to,
            merged: entries(merged),
            returned: entries(returned),
            working: entries(working),
            waiting: entries(waiting),
            boss: boss
                .iter()
                .filter(|item| shows_on_phones(item))
                .map(|item| self.inbox_item(project, item))
                .collect(),
            quota: quotas
                .iter()
                .filter(|one| self.lists(&one.worker))
                .map(|one| phone::CrewDigestQuota {
                    worker: self.worker_ref(&one.worker),
                    name: name_of(&one.name),
                    windows: self.usage_windows(&one.worker, &one.windows),
                    holds_new_starts: one.holds_new_starts,
                })
                .collect(),
            next: None,
        }
    }
}

/// A rule 駕駛員 proposes is confirmed at the computer only: phones are not shown it.
pub(crate) fn shows_on_phones(item: &local::CrewInboxItem) -> bool {
    item.kind != local::CrewInboxKind::Rule
}

/// Normal is left out.
fn urgency_of(urgency: local::CrewUrgency) -> Option<phone::CrewUrgency> {
    (!urgency.is_normal()).then(|| words::urgency(urgency))
}

/// A member's own words on a command it asks for: a model's, which only invisible characters
/// were kept out of, so each line that looks like it holds a secret goes too.
pub(super) fn said_summary(places: &Places, summary: &str) -> String {
    cut_chars(&places.output(summary), MAX_CREW_COMMAND_SUMMARY_CHARS).to_owned()
}

/// 駕駛員's advice on a command it passed on, its note read as [`said_summary`] is.
pub(super) fn said_passed_on(
    places: &Places,
    passed_on: &local::CrewPassedOn,
) -> phone::CrewPassedOn {
    phone::CrewPassedOn {
        advice: passed_on.advice.as_ref().map(|advice| phone::CrewAdvice {
            approve: advice.approve,
            note: advice
                .note
                .as_deref()
                .map(|note| places.said(note, CREW_ASK_BYTES)),
        }),
        at: passed_on.at,
    }
}

fn digest_entry(entry: &local::CrewDigestEntry, places: &Places) -> phone::CrewDigestEntry {
    let local::CrewDigestEntry {
        task,
        goal,
        title,
        reference,
        member_name,
        at,
        how,
        reason,
    } = entry;
    phone::CrewDigestEntry {
        task: task.clone(),
        goal: goal.clone(),
        title: places.line(title, CREW_LINE_BYTES),
        reference: reference.as_deref().map(name_of),
        member_name: name_of(member_name),
        at: *at,
        how: how.map(words::closed),
        reason: reason
            .as_deref()
            .map(|reason| places.plain(reason, CREW_LINE_BYTES)),
    }
}
