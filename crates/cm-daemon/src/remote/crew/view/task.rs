use cm_chat_proto::ChatRef;
use cm_proto::{CrewEventKind, CrewQuestionKind, CrewQuestionTo, CrewTaskDetail, TeamMemberRef};
use cm_remote::api as phone;
use cm_remote::api::limits::{
    CREW_LINE_BYTES, CREW_QUESTION_BYTES, CREW_REPORT_BYTES, CREW_SPEC_BYTES,
};

use super::text::Places;
use super::{MAX_FILE_BYTES, View, account, inbox, name_of, words, worker};

/// Tasks another waits for, and capacities it takes, a phone is shown.
const MAX_LISTED: usize = 50;
/// What a phone is told of a merge the project's queue took, in the computer's words.
const HANDED_IN: &str =
    "Handed in to the project's merge queue; the task closes once the queue merges it.";
const MAX_OPTIONS: usize = 8;

impl View {
    pub(crate) fn task(&self, task: &cm_proto::CrewTask) -> phone::CrewTask {
        self.shown(self.task_in(task, &self.places_of(task)))
    }

    fn task_in(&self, task: &cm_proto::CrewTask, places: &Places) -> phone::CrewTask {
        let (chat, is_chat_live) = self.task_chat(task);
        let cm_proto::CrewTask {
            id,
            goal,
            project,
            title,
            reference,
            member,
            member_name,
            worker: who,
            worker_name,
            // With what else is known of its worker ([`View::runs_with`]).
            model: _,
            effort: _,
            tier: _,
            state,
            next,
            activity,
            wait,
            question,
            stop,
            outcome,
            summary,
            closed,
            depends_on,
            uses,
            workspace,
            branch,
            worktree: _,
            changes,
            chat: _,
            host: _,
            session: _,
            has_transcript,
            input,
            unread,
            created_at,
            started_at,
            settled_at,
            since,
            // In its notes.
            scope: _,
            overlaps: _,
            outside_scope: _,
            variant: _,
            forked_from: _,
            review: _,
            standing: _,
            hand_in: _,
            result,
            last_tool: _,
            last_output_at: _,
            build_queue: _,
            is_restricted: _,
            board,
            verification,
            // Not on phones yet.
            agents: _,
        } = task;
        phone::CrewTask {
            id: id.clone(),
            goal: goal.clone(),
            project: project.clone(),
            title: places.line(title, CREW_LINE_BYTES),
            reference: reference.as_deref().map(name_of),
            member: member.clone(),
            member_name: name_of(member_name),
            worker: worker(who),
            worker_name: name_of(worker_name),
            runs: self.runs_with(task, places),
            state: words::task_state(*state),
            next: words::next(*next),
            activity: activity.as_ref().map(|activity| phone::CrewActivity {
                kind: words::activity(activity.kind),
                text: activity
                    .text
                    .as_deref()
                    .map(|text| places.line(text, CREW_LINE_BYTES)),
                since: activity.since,
            }),
            wait: wait.as_ref().map(|wait| {
                let shown = phone::CrewWait {
                    reason: words::wait(wait.reason),
                    tasks: wait.tasks.iter().take(MAX_LISTED).cloned().collect(),
                    capacity: wait.capacity.as_deref().map(name_of),
                    until: wait.until,
                    short: wait.short.map(words::shortage),
                    wider: wait.wider.as_ref().map(|wider| self.wider(wider)),
                    ..phone::CrewWait::default()
                };
                self.wait_more(task, wait, shown)
            }),
            question: question.as_ref().map(|question| {
                let is_command = question.kind == Some(CrewQuestionKind::Command);
                let shown = phone::CrewQuestion {
                    id: question.id.clone(),
                    text: places.text(&question.text, CREW_QUESTION_BYTES),
                    // A command is decided on with `crew.approve`: nothing to choose here.
                    options: question
                        .options
                        .iter()
                        .filter(|_| question.kind != Some(CrewQuestionKind::Command))
                        .take(MAX_OPTIONS)
                        .map(|option| places.line(option, CREW_LINE_BYTES))
                        .collect(),
                    // One 駕駛員 passed on is the person's to decide, as the task's next step says.
                    to: words::question_to(if question.passed_on.is_some() {
                        CrewQuestionTo::You
                    } else {
                        question.to
                    }),
                    at: question.at,
                    kind: None,
                    command: None,
                    summary: question
                        .summary
                        .as_deref()
                        .filter(|_| is_command)
                        .map(|summary| inbox::said_summary(places, summary)),
                    passed_on: question
                        .passed_on
                        .as_ref()
                        .filter(|_| is_command)
                        .map(|passed_on| inbox::said_passed_on(places, passed_on)),
                };
                Self::question_more(question, shown)
            }),
            stop: stop.as_ref().map(|stop| phone::CrewStop {
                reason: words::stop(stop.reason),
                detail: stop
                    .detail
                    .as_deref()
                    .map(|detail| places.plain(detail, CREW_LINE_BYTES)),
                cause: stop.cause.map(words::stop_cause),
            }),
            outcome: outcome.map(words::outcome),
            summary: summary
                .as_deref()
                .map(|summary| places.line(summary, CREW_LINE_BYTES)),
            closed: closed.as_ref().map(|closed| phone::CrewClosed {
                how: words::closed(closed.how),
                commit: closed.commit.clone(),
                by: words::actor(closed.by),
                at: closed.at,
                keeps_worktree: closed.keeps_worktree,
                landed_at: closed.landed_at,
            }),
            depends_on: depends_on.iter().take(MAX_LISTED).cloned().collect(),
            uses: uses
                .iter()
                .take(MAX_LISTED)
                .map(|name| name_of(name))
                .collect(),
            workspace: words::workspace(*workspace),
            branch: branch.as_deref().map(name_of),
            changes: changes.map(|changes| phone::CrewChanges {
                files: changes.files,
                insertions: changes.insertions,
                deletions: changes.deletions,
            }),
            chat,
            is_chat_live,
            has_transcript: *has_transcript,
            is_live: input.is_live,
            can_continue: input.can_continue,
            unread: *unread,
            created_at: *created_at,
            started_at: *started_at,
            settled_at: *settled_at,
            since: *since,
            notes: self.notes(task, places),
            result: result.map(words::task_result),
            board: self.task_board(board.as_ref()),
            verification: self.verification(verification.as_ref()),
        }
    }

    /// Its account's conversation: the running one, else its record.
    fn task_chat(&self, task: &cm_proto::CrewTask) -> (Option<ChatRef>, bool) {
        if let Some(chat) = &task.chat {
            return (Some(chat.clone()), true);
        }
        let chat = match (&task.worker, &task.session) {
            (TeamMemberRef::Account(id), Some(session))
                if self.crew.name_of(&task.worker).is_some() =>
            {
                Some(ChatRef {
                    instance: account(*id),
                    session: session.to_ascii_lowercase(),
                })
            }
            _ => None,
        };
        (chat, false)
    }

    pub(crate) fn detail(&self, detail: &CrewTaskDetail) -> phone::CrewTaskDetail {
        let CrewTaskDetail {
            task,
            spec,
            model,
            effort,
            tier,
            report,
            kept,
            files,
            history,
            report_card,
            watches,
        } = detail;
        let places = self.places_of(task);
        self.shown(phone::CrewTaskDetail {
            task: Box::new(self.task_in(task, &places)),
            spec: places.text(spec, CREW_SPEC_BYTES),
            model: model.clone(),
            effort: effort.clone(),
            tier: tier.clone(),
            report: report.clone().map(|report| {
                places.text(&crate::crew::report_for_person(report), CREW_REPORT_BYTES)
            }),
            kept: kept
                .as_deref()
                .map(|kept| places.plain(kept, CREW_LINE_BYTES)),
            files: files
                .iter()
                .map(|file| phone::CrewChangedFile {
                    path: places.line(&file.path, MAX_FILE_BYTES),
                    added: file.added,
                    removed: file.removed,
                })
                .collect(),
            files_total: None,
            history: history
                .iter()
                .map(|event| phone::CrewHistoryEntry {
                    at: event.at,
                    by: event.by.map(words::speaker),
                    what: words::history(event.what),
                    // What nobody said, the program did. A decision's words are the command it was
                    // about, which a phone is not told.
                    text: event
                        .text
                        .as_deref()
                        .filter(|_| {
                            !matches!(event.what, CrewEventKind::Approved | CrewEventKind::Denied)
                        })
                        .map(|text| match event.by {
                            Some(_) => places.line(text, CREW_LINE_BYTES),
                            None => places.plain(text, CREW_LINE_BYTES),
                        }),
                })
                .collect(),
            report_card: report_card
                .as_ref()
                .map(|card| self.report_card(task, card, &places)),
            watches: watches
                .iter()
                .take(MAX_LISTED)
                .map(|watch| self.watch(watch))
                .collect(),
        })
    }

    pub(crate) fn sent(&self, sent: &cm_proto::CrewSent) -> phone::CrewSent {
        self.shown(phone::CrewSent {
            id: sent.id.clone(),
            when: words::delivery(sent.when),
            state: words::delivery_state(sent.state),
            task: Box::new(self.task(&sent.task)),
        })
    }

    pub(crate) fn merge(&self, merge: &cm_proto::CrewMerge) -> phone::CrewMerge {
        let places = self.places_of(&merge.task);
        let is_handed_in = merge.result == cm_proto::CrewMergeResult::HandedIn;
        let reason = merge
            .reason
            .as_deref()
            .or(is_handed_in.then_some(HANDED_IN));
        self.shown(phone::CrewMerge {
            task: self.task_in(&merge.task, &places),
            result: words::merge_result(merge.result),
            files: self.files(&merge.files),
            reason: reason.map(|reason| places.plain(reason, CREW_LINE_BYTES)),
            is_handed_in,
        })
    }
}
