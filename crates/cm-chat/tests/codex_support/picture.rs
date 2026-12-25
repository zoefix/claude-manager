//! A conversation's whole screen in words, one line for each thing in it, for a person to read.
//! Ids and times stay out of it: a recording made anew has others.

use std::fmt::Debug;

use cm_chat::codex::CodexConversation;
use cm_chat_proto::desktop::ChatDesktop;
use cm_chat_proto::{
    Card, CardAnswer, CardAsk, CardState, ChatEventBody, ChatItem, FileChange, ItemBody,
    PlanDecision, ToolCall, ToolDetail, notice,
};

use super::viewer::Viewer;

/// How much of a long text's start and end is shown.
const HEAD: usize = 90;
const TAIL: usize = 40;

pub fn picture_of(viewer: &Viewer, conversation: &CodexConversation) -> String {
    let mut lines = vec![standing(viewer)];
    let mut group: Option<String> = None;
    for item in viewer.ordered() {
        let (row, own_group) = row_of(item, group.as_deref());
        lines.push(row);
        group = own_group;
    }
    for entry in &viewer.queue {
        let mut row = format!("waits {}", quote(&entry.text));
        mark(
            &mut row,
            !entry.images.is_empty(),
            &images(entry.images.len()),
        );
        mark(&mut row, entry.is_failed, "failed");
        if let Some(stage) = entry.stage {
            mark(&mut row, true, &word(stage));
        }
        lines.push(row);
    }
    lines.extend(panel(&conversation.chat_desktop()));
    if let Some(refusal) = conversation.refusal() {
        lines.push(without_ids(&format!("refused {refusal:?}")));
    }
    if let Some(ChatEventBody::Ended { reason }) = &viewer.end {
        lines.push(format!("ended {}", word(reason)));
    }
    lines.push(String::new());
    lines.join("\n")
}

/// The header: where the conversation stands and what it runs on.
fn standing(viewer: &Viewer) -> String {
    let mut row = "nothing said yet".to_owned();
    if let Some(status) = &viewer.status {
        row = word(status.state);
        mark(&mut row, !status.is_live, "not live");
        if let Some(why) = status.cannot_send {
            mark(&mut row, true, &format!("cannot send: {}", word(why)));
        }
    }
    if let Some(controls) = &viewer.controls {
        let mode = controls.mode.map_or("unknown".to_owned(), word);
        let model = controls.model.as_deref().unwrap_or("unknown");
        let effort = controls.effort.as_deref().unwrap_or("unknown");
        row.push_str(&format!(" · mode {mode} · model {model} · effort {effort}"));
        if let Some(switching) = &controls.switching {
            row.push_str(&format!(" · switching {switching:?}"));
        }
    }
    row
}

/// One item, and the group its call is in: the calls of one are shown as one line.
fn row_of(item: &ChatItem, last_group: Option<&str>) -> (String, Option<String>) {
    let mut group = None;
    let mut row = match &item.body {
        ItemBody::User {
            text,
            images: shown,
            from_queue,
            is_automatic,
            is_report,
            ..
        } => {
            let mut row = format!("user {}", quote(text));
            mark(&mut row, !shown.is_empty(), &images(shown.len()));
            mark(&mut row, *from_queue, "from queue");
            mark(&mut row, *is_automatic, "automatic");
            mark(&mut row, *is_report, "report");
            row
        }
        ItemBody::Assistant {
            text, is_streaming, ..
        } => {
            let mut row = format!("says {}", quote(text));
            mark(&mut row, *is_streaming, "still typing");
            row
        }
        ItemBody::Thinking {
            text, is_streaming, ..
        } => {
            let mut row = format!("thinks {}", quote(text));
            mark(&mut row, *is_streaming, "still typing");
            row
        }
        ItemBody::Tool(call) => {
            group = Some(call.group.clone());
            let is_next = last_group == Some(call.group.as_str());
            tool(call, if is_next { "tool+" } else { "tool" })
        }
        ItemBody::Card(card) => card_row(card),
        ItemBody::Notice { code, params } => {
            let mut row = format!("notice {code}");
            for (name, value) in params.iter().filter(|(name, _)| *name != notice::REF) {
                row.push_str(&format!(" · {name} {}", quote(value)));
            }
            row
        }
        ItemBody::TurnEnd {
            reason,
            files,
            tokens,
            ..
        } => {
            let mut row = format!("end {}", word(reason));
            if let Some(tokens) = tokens {
                let (read, written) = (tokens.cache_read, tokens.cache_write);
                let (input, output) = (tokens.input, tokens.output);
                row.push_str(&format!(
                    " · tokens {input} in {output} out {read}/{written} cache"
                ));
            }
            for file in files {
                row.push_str(&format!(" · {}", change(file)));
            }
            row
        }
        other => format!("{other:?}"),
    };
    if let Some(fallback) = &item.fallback {
        row.push_str(&format!(" · in words {}", quote(fallback)));
    }
    (row, group)
}

fn tool(call: &ToolCall, head: &str) -> String {
    let mut row = format!("{head} {} {}", call.name, word(call.state));
    mark(&mut row, call.is_blocked, "blocked");
    mark(&mut row, call.is_refused, "refused");
    if let Some(target) = &call.target {
        row.push_str(&format!(" {}", quote(target)));
    }
    if let Some(file) = &call.file_change {
        row.push_str(&format!(" · {}", change(file)));
    }
    if let Some(input) = &call.input {
        row.push_str(&format!(" · given {}", quote(&input.to_string())));
    }
    if let Some(output) = &call.output {
        row.push_str(&format!(" · gave {}", quote(output)));
    }
    if let Some(detail) = &call.detail {
        row.push_str(&format!(" · {}", detail_of(detail)));
    }
    row
}

fn detail_of(detail: &ToolDetail) -> String {
    match detail {
        ToolDetail::Bash {
            is_interrupted,
            note,
            ..
        } => {
            let mut row = "a command's".to_owned();
            mark(&mut row, *is_interrupted, "interrupted");
            mark(&mut row, !note.is_empty(), note);
            row
        }
        ToolDetail::Patch {
            hunks, is_new_file, ..
        } => {
            let lines: Vec<String> = hunks.iter().flat_map(|hunk| hunk.lines.clone()).collect();
            let mut row = format!("a patch {}", quote(&lines.join("\n")));
            mark(&mut row, *is_new_file, "new file");
            row
        }
        ToolDetail::Sources { query, sources } => {
            format!("sources for {}: {}", quote(query), sources.len())
        }
        ToolDetail::Image { media_type, .. } => format!("an image {}", word(media_type)),
        other => format!("{other:?}"),
    }
}

fn change(file: &FileChange) -> String {
    let mut row = format!("{} +{} -{}", file.path, file.added, file.removed);
    mark(&mut row, file.is_created, "created");
    row
}

fn card_row(card: &Card) -> String {
    let mut row = match &card.ask {
        CardAsk::Permission {
            tool,
            subject,
            description,
            options,
            detail,
            ..
        } => {
            let mut row = format!("card {tool} {}", quote(subject));
            if let Some(description) = description {
                row.push_str(&format!(" · because {}", quote(description)));
            }
            for option in options {
                let subjects = option.subjects.join(", ");
                let (kind, scope) = (word(option.kind), word(option.scope));
                row.push_str(&format!(" · or always {kind} {scope} {}", quote(&subjects)));
            }
            if let Some(detail) = detail {
                row.push_str(&format!(" · in full {}", quote(detail)));
            }
            row
        }
        CardAsk::Question {
            questions,
            is_in_passing,
        } => {
            let mut row = "card asks".to_owned();
            mark(&mut row, *is_in_passing, "in passing");
            for question in questions {
                let options = question.options.iter();
                let labels: Vec<&str> = options.map(|option| option.label.as_str()).collect();
                let mut header = question.header.clone().unwrap_or_default();
                mark(&mut header, question.is_secret, "secret");
                row.push_str(&format!(
                    " · {header}: {} {labels:?}",
                    quote(&question.text)
                ));
            }
            row
        }
        CardAsk::PlanReview { plan, then, .. } => {
            let modes: Vec<String> = then.iter().map(word).collect();
            format!("card plan {} · then {}", quote(plan), modes.join(" or "))
        }
        other => format!("card {other:?}"),
    };
    let state = match &card.state {
        CardState::Pending => "waits".to_owned(),
        CardState::Answered { answer, by, .. } => format!("{} by {}", answered(answer), word(by)),
        CardState::Cancelled => "cancelled".to_owned(),
        other => format!("{other:?}"),
    };
    row.push_str(&format!(" → {state}"));
    row
}

fn answered(answer: &CardAnswer) -> String {
    match answer {
        CardAnswer::Permission {
            decision,
            option,
            note,
        } => {
            let mut row = word(decision);
            if option.is_some() {
                row.push_str(" always");
            }
            if let Some(note) = note {
                row.push_str(&format!(" {}", quote(note)));
            }
            row
        }
        CardAnswer::Question {
            is_skipped: true, ..
        } => "skipped".to_owned(),
        CardAnswer::Question { answers, .. } => {
            let said = answers.iter().map(|answer| match &answer.other {
                Some(own) => format!("{:?} and {}", answer.labels, quote(own)),
                None => format!("{:?}", answer.labels),
            });
            said.collect::<Vec<_>>().join(", ")
        }
        CardAnswer::Plan {
            decision: PlanDecision::Approve { then },
        } => format!("approved {}", word(then)),
        CardAnswer::Plan {
            decision: PlanDecision::KeepPlanning { note },
        } => format!("keeps planning {}", quote(note)),
        other => format!("{other:?}"),
    }
}

/// The desktop's panel beside the conversation.
fn panel(desktop: &ChatDesktop) -> Vec<String> {
    let mut lines = Vec::new();
    let skills = desktop.commands.iter().filter(|command| command.is_skill);
    for skill in skills {
        lines.push(format!(
            "skill {} {}",
            skill.name,
            quote(&skill.description)
        ));
    }
    for step in &desktop.plan {
        lines.push(format!(
            "plan {} {}",
            word(step.status),
            quote(&step.content)
        ));
    }
    for task in &desktop.tasks {
        let (kind, state) = (word(task.kind), word(task.state));
        let mut row = format!("task {kind} {state} {}", quote(&task.title));
        mark(&mut row, task.is_background, "in the background");
        lines.push(row);
    }
    for server in desktop.mcp_servers.iter().flatten() {
        let mut row = format!("mcp {} {}", server.name, word(server.status));
        mark(&mut row, !server.error.is_empty(), &quote(&server.error));
        lines.push(row);
    }
    if let Some(usage) = &desktop.usage {
        let of = |count: Option<String>| count.unwrap_or_else(|| "?".to_owned());
        let used = of(usage.context_tokens.map(|tokens| tokens.to_string()));
        let window = of(usage.context_window.map(|tokens| tokens.to_string()));
        let mut row = format!("usage {used} of {window} tokens");
        for limit in &usage.rate_limits {
            row.push_str(&format!(" · {} {}%", limit.kind, limit.percent_used));
        }
        lines.push(row);
    }
    if let Some(limit) = &desktop.usage_limit {
        lines.push(format!("limit {limit:?}"));
    }
    if desktop.compacting_since.is_some() {
        lines.push("compacting".to_owned());
    }
    lines
}

fn mark(row: &mut String, is_so: bool, words: &str) {
    if is_so {
        row.push_str(&format!(" [{words}]"));
    }
}

fn images(count: usize) -> String {
    format!("{count} images")
}

fn word(value: impl Debug) -> String {
    format!("{value:?}").to_lowercase()
}

/// One line of a text, its middle left out when it is long.
fn quote(text: &str) -> String {
    let text = without_ids(text);
    let count = text.chars().count();
    if count <= HEAD + TAIL {
        return format!("{text:?}");
    }
    let head: String = text.chars().take(HEAD).collect();
    let tail: String = text.chars().skip(count - TAIL).collect();
    format!("{head:?} … {tail:?} ({count} characters)")
}

/// `text` with every id in it, also that of a commit, written as `ID`.
fn without_ids(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        if next.is_ascii_hexdigit()
            && let Some(after) = after_id(rest)
        {
            kept.push_str("ID");
            rest = after;
        } else {
            kept.push(next);
            rest = &rest[next.len_utf8()..];
        }
    }
    kept
}

/// What follows the id that `text` begins with.
fn after_id(text: &str) -> Option<&str> {
    let kinds: [&[usize]; 2] = [&[8, 4, 4, 4, 12], &[40]];
    let is_hex = |part: &str| part.chars().all(|c| c.is_ascii_hexdigit());
    kinds.iter().find_map(|lengths| {
        let length = lengths.iter().sum::<usize>() + lengths.len() - 1;
        let (id, after) = text.split_at_checked(length)?;
        let is_long_so = id.split('-').map(str::len).eq(lengths.iter().copied());
        (is_long_so && id.split('-').all(is_hex)).then_some(after)
    })
}
