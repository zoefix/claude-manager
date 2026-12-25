//! Tool calls (`protocol.md`, 對照表: `tool_start`／`tool_end` → `ItemAdded Tool(running)`／
//! `ItemChanged Tool`, `fileChange` from the patch). A subagent's calls go to the desktop's
//! tasks instead, which are the reducer's.

use cm_chat_proto::limits::{self, MAX_TOOL_OUTPUT_BYTES};
use cm_chat_proto::{
    FileChange, ImageType, PatchHunk, Source, ToolCall, ToolCategory, ToolDetail, ToolState,
};
use serde_json::Value;

use crate::wire::{self, BridgeEvent, ImageMediaType};

/// The CLI's documented words for a call its worktree isolation refused.
const ISOLATION_REFUSALS: [&str; 6] = [
    "is isolated in the worktree",
    "resolved to the shared checkout",
    "is in a different worktree",
    "too complex to verify that it stays inside the worktree",
    "blocked because the path is spelled in a form that cannot be safely resolved",
    "blocked because the path is network-shaped",
];

/// Fields that name what a call acts on, in the order they are looked for.
const TARGET_FIELDS: [&str; 9] = [
    "command",
    "file_path",
    "notebook_path",
    "path",
    "pattern",
    "url",
    "query",
    "skill",
    "description",
];

/// Which phrase of a group's summary a tool counts under.
pub fn tool_category(tool: &str) -> ToolCategory {
    match tool {
        "Bash" => ToolCategory::Command,
        "Read" => ToolCategory::Read,
        "Write" => ToolCategory::Create,
        "Edit" | "MultiEdit" | "NotebookEdit" => ToolCategory::Edit,
        "Grep" | "Glob" | "ToolSearch" => ToolCategory::Search,
        "WebFetch" | "WebSearch" => ToolCategory::Web,
        "Agent" | "Task" => ToolCategory::Agent,
        _ => ToolCategory::Other,
    }
}

/// What a call acts on: `full` as given, `short` its first line with a path as its file name
/// and a URL as its host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolTarget {
    pub short: String,
    pub full: String,
}

pub fn tool_target(input: &Value) -> Option<ToolTarget> {
    let fields = input.as_object()?;
    TARGET_FIELDS.into_iter().find_map(|field| {
        let value = fields
            .get(field)?
            .as_str()
            .filter(|value| !value.is_empty())?;
        let line = value.split('\n').next().unwrap_or_default();
        Some(ToolTarget {
            short: shorten(line, field),
            full: value.to_owned(),
        })
    })
}

fn shorten(value: &str, field: &str) -> String {
    match field {
        "url" => host_of(value).unwrap_or(value).to_owned(),
        "file_path" | "notebook_path" | "path" => value
            .split('/')
            .rfind(|segment| !segment.is_empty())
            .unwrap_or(value)
            .to_owned(),
        _ => value.to_owned(),
    }
}

/// The host (and port) of an absolute URL; `None` for anything that is not one.
fn host_of(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    let is_scheme = scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    (is_scheme && !host.is_empty()).then_some(host)
}

pub fn is_isolation_refusal(text: &str) -> bool {
    ISOLATION_REFUSALS
        .iter()
        .any(|fragment| text.contains(fragment))
}

/// The item a main-loop call starts as. `group` is the call's own id: joining a run of calls
/// into one group needs the items before it, which the reducer has.
pub fn started_call(event: &BridgeEvent) -> Option<ToolCall> {
    let BridgeEvent::ToolStart {
        id,
        tool,
        input,
        agent: None,
    } = event
    else {
        return None;
    };
    Some(ToolCall {
        call: id.clone(),
        name: tool.clone(),
        category: tool_category(tool),
        group: id.clone(),
        target: input
            .as_ref()
            .and_then(tool_target)
            .map(|target| limits::one_line(&target.short))
            .filter(|target| !target.is_empty()),
        state: ToolState::Running,
        is_blocked: false,
        is_refused: false,
        file_change: None,
        input: input.as_ref().map(limits::bound_tool_input),
        output: None,
        output_total: None,
        detail: None,
        ended_at: None,
        crew: None,
    })
}

/// What a `tool_end` changes in its call's item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutcome {
    pub call: String,
    pub state: ToolState,
    pub output: String,
    pub output_total: Option<u32>,
    pub is_blocked: bool,
    pub file_change: Option<FileChange>,
    pub detail: Option<ToolDetail>,
}

impl ToolOutcome {
    pub fn apply_to(self, call: &mut ToolCall) {
        call.state = self.state;
        call.output = Some(self.output);
        call.output_total = self.output_total;
        call.is_blocked = self.is_blocked;
        if self.file_change.is_some() {
            call.file_change = self.file_change;
        }
        call.detail = self.detail;
    }
}

/// The end of a main-loop call; `None` for any other event.
pub fn ended_call(event: &BridgeEvent) -> Option<ToolOutcome> {
    let BridgeEvent::ToolEnd {
        id,
        is_error,
        text,
        agent: None,
        detail,
        ..
    } = event
    else {
        return None;
    };
    let output = limits::head_and_tail(text, MAX_TOOL_OUTPUT_BYTES);
    let detail = detail.as_ref().filter(|_| !is_error);
    Some(ToolOutcome {
        call: id.clone(),
        state: if *is_error {
            ToolState::Error
        } else {
            ToolState::Done
        },
        output: output.text,
        output_total: output.total,
        is_blocked: *is_error && is_isolation_refusal(text),
        file_change: detail.and_then(file_change_of),
        detail: detail.map(contract_detail),
    })
}

fn saturate(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The change a patch made: lines it added and removed.
fn file_change_of(detail: &wire::ToolDetail) -> Option<FileChange> {
    let wire::ToolDetail::Patch {
        path,
        hunks,
        is_new_file,
        ..
    } = detail
    else {
        return None;
    };
    let lines = || hunks.iter().flat_map(|hunk| hunk.lines.iter());
    let counted = |mark| saturate(lines().filter(|line| line.starts_with(mark)).count() as u64);
    Some(FileChange {
        path: path.clone(),
        added: counted('+'),
        removed: counted('-'),
        is_created: *is_new_file,
    })
}

fn contract_detail(detail: &wire::ToolDetail) -> ToolDetail {
    match detail {
        wire::ToolDetail::Bash {
            stdout,
            stderr,
            is_interrupted,
            note,
            cut_chars,
        } => ToolDetail::Bash {
            stdout: stdout.clone(),
            stderr: stderr.clone(),
            is_interrupted: *is_interrupted,
            note: note.clone(),
            cut_chars: saturate(*cut_chars),
        },
        wire::ToolDetail::Patch {
            path,
            hunks,
            is_new_file,
            cut_lines,
        } => ToolDetail::Patch {
            path: path.clone(),
            hunks: hunks
                .iter()
                .map(|hunk| PatchHunk {
                    old_start: saturate(hunk.old_start),
                    old_lines: saturate(hunk.old_lines),
                    new_start: saturate(hunk.new_start),
                    new_lines: saturate(hunk.new_lines),
                    lines: hunk.lines.clone(),
                })
                .collect(),
            is_new_file: *is_new_file,
            cut_lines: saturate(*cut_lines),
        },
        wire::ToolDetail::Sources { query, sources } => ToolDetail::Sources {
            query: query.clone(),
            sources: sources
                .iter()
                .map(|source| Source {
                    title: source.title.clone(),
                    url: source.url.clone(),
                })
                .collect(),
        },
        wire::ToolDetail::Fetch { url, code, bytes } => ToolDetail::Fetch {
            url: url.clone(),
            code: code.and_then(|code| u16::try_from(code).ok()),
            bytes: *bytes,
        },
        wire::ToolDetail::Image {
            media_type,
            data,
            bytes,
        } => ToolDetail::Image {
            media_type: match media_type {
                ImageMediaType::Png => ImageType::Png,
                ImageMediaType::Jpeg => ImageType::Jpeg,
                ImageMediaType::Gif => ImageType::Gif,
                ImageMediaType::Webp => ImageType::Webp,
            },
            data: data.clone(),
            bytes: *bytes,
        },
    }
}
