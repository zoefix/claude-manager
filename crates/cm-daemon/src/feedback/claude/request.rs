//! What Claude asked to send, checked: the arguments of `submit_feedback`, and the report's
//! title and description written from them, cleaned the way logs are.

use cm_model::Language;
use cm_model::redact::{self, Counts, Scrubber};
use cm_proto::{FeedbackKind, MAX_FEEDBACK_DESCRIPTION, MAX_FEEDBACK_TITLE};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

pub(super) const MAX_SUMMARY: usize = MAX_FEEDBACK_TITLE;
pub(super) const MAX_DETAILS: usize = 8000;
pub(super) const MAX_STEPS: usize = 4000;
pub(super) const MAX_EXPECTED: usize = 2000;
pub(super) const MAX_SCREENSHOTS: usize = 6;
const MAX_PATH_BYTES: usize = 4096;
const PICTURE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Request {
    pub(super) kind: FeedbackKind,
    pub(super) summary: String,
    pub(super) details: String,
    pub(super) steps: Option<String>,
    pub(super) expected: Option<String>,
    /// Absolute Linux paths.
    pub(super) screenshots: Vec<String>,
    pub(super) include_logs: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    kind: String,
    summary: String,
    details: String,
    #[serde(default)]
    steps: Option<String>,
    #[serde(default)]
    expected: Option<String>,
    #[serde(default)]
    screenshots: Option<Vec<String>>,
    #[serde(default)]
    include_logs: Option<bool>,
}

/// Checks `arguments`; relative screenshot paths start at `cwd`, the session's Linux folder.
pub(super) fn parse(arguments: Value, cwd: &str) -> Result<Request, String> {
    let arguments: Arguments = serde_json::from_value(arguments)
        .map_err(|error| format!("the arguments are not valid: {error}"))?;
    let kind = match arguments.kind.as_str() {
        "bug" => FeedbackKind::Bug,
        "suggestion" => FeedbackKind::Suggestion,
        _ => return Err("kind must be \"bug\" or \"suggestion\"".into()),
    };
    let summary = arguments.summary.trim().to_owned();
    let summary_chars = summary.chars().count();
    if summary_chars == 0 || summary_chars > MAX_SUMMARY || summary.chars().any(char::is_control) {
        return Err(format!(
            "summary must be one line of 1 to {MAX_SUMMARY} characters"
        ));
    }
    let details = text("details", &arguments.details, MAX_DETAILS)?
        .ok_or("details must say what happened or what you suggest")?;
    let steps = match &arguments.steps {
        Some(steps) => text("steps", steps, MAX_STEPS)?,
        None => None,
    };
    let expected = match &arguments.expected {
        Some(expected) => text("expected", expected, MAX_EXPECTED)?,
        None => None,
    };
    let given = arguments.screenshots.unwrap_or_default();
    if given.len() > MAX_SCREENSHOTS {
        return Err(format!("attach at most {MAX_SCREENSHOTS} screenshots"));
    }
    let mut screenshots: Vec<String> = Vec::new();
    for path in &given {
        let path = picture_path(path, cwd)?;
        if !screenshots.contains(&path) {
            screenshots.push(path);
        }
    }
    Ok(Request {
        kind,
        include_logs: arguments.include_logs.unwrap_or(kind == FeedbackKind::Bug),
        summary,
        details,
        steps,
        expected,
        screenshots,
    })
}

/// Free text of at most `limit` characters, line breaks and tabs allowed; `None` when blank.
fn text(field: &str, value: &str, limit: usize) -> Result<Option<String>, String> {
    let value = value.replace("\r\n", "\n");
    let value = value.trim();
    if value.chars().count() > limit {
        return Err(format!("{field} must be at most {limit} characters"));
    }
    if value
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(format!("{field} holds control characters"));
    }
    Ok((!value.is_empty()).then(|| value.to_owned()))
}

/// An absolute, clean Linux path to a picture; `.` and `..` are resolved by name.
fn picture_path(path: &str, cwd: &str) -> Result<String, String> {
    if path.is_empty()
        || path.len() > MAX_PATH_BYTES
        || path.chars().any(char::is_control)
        || path.starts_with('~')
    {
        return Err(format!(
            "screenshot paths must be absolute Linux paths or relative to your working folder (~ is not expanded): {}",
            shown(path)
        ));
    }
    let joined = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("{}/{path}", cwd.trim_end_matches('/'))
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let absolute = format!("/{}", parts.join("/"));
    let extension = parts
        .last()
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, extension)| extension.to_ascii_lowercase());
    if !extension.is_some_and(|extension| PICTURE_EXTENSIONS.contains(&extension.as_str())) {
        return Err(format!(
            "screenshots must be PNG, JPEG, WebP or GIF files: {}",
            shown(&absolute)
        ));
    }
    Ok(absolute)
}

/// A path as an error message quotes it: on one line, not too long.
pub(super) fn shown(path: &str) -> String {
    let flat: String = path
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect();
    if flat.chars().count() <= 200 {
        flat
    } else {
        format!("{}…", flat.chars().take(200).collect::<String>())
    }
}

impl Request {
    /// What tells two reports apart for the once-a-day rule: the summary, ignoring case and
    /// spacing. Only its hash is kept.
    pub(super) fn summary_key(&self) -> String {
        let normal = self
            .summary
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        Sha256::digest(normal.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// The title and description the server gets: masked like logs, with headings in the
    /// app's language and a line saying Claude sent it.
    pub(super) fn compose(
        &self,
        scrubber: &Scrubber,
        language: Language,
        account: &str,
    ) -> (String, String) {
        let mut counts = Counts::default();
        let mut clean = |text: &str| redact::text(scrubber, text, &mut counts);
        let title: String = clean(&self.summary)
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(MAX_FEEDBACK_TITLE)
            .collect();
        let words = Words::of(language);
        let mut description = clean(&self.details);
        if let Some(steps) = &self.steps {
            description.push_str(&format!("\n\n{}\n{}", words.steps, clean(steps)));
        }
        if let Some(expected) = &self.expected {
            description.push_str(&format!("\n\n{}\n{}", words.expected, clean(expected)));
        }
        let footer = words.footer.replace("{account}", account);
        description.push_str(&format!("\n\n— {footer}"));
        let description = description.chars().take(MAX_FEEDBACK_DESCRIPTION).collect();
        (title.trim().to_owned(), description)
    }
}

struct Words {
    steps: &'static str,
    expected: &'static str,
    footer: &'static str,
}

impl Words {
    fn of(language: Language) -> Self {
        match language {
            Language::ZhTw => Self {
                steps: "重現步驟：",
                expected: "預期結果：",
                footer: "由帳號「{account}」沙箱裡的程式助手透過 Claude Manager 內建的 cm-feedback 工具送出。",
            },
            Language::ZhCn => Self {
                steps: "复现步骤：",
                expected: "预期结果：",
                footer: "由账号“{account}”沙箱中的编程助手通过 Claude Manager 内置的 cm-feedback 工具发送。",
            },
            Language::Ja => Self {
                steps: "再現手順：",
                expected: "期待される動作：",
                footer: "アカウント「{account}」のサンドボックス内のコーディングアシスタントが、Claude Manager 内蔵の cm-feedback ツールで送信しました。",
            },
            Language::En => Self {
                steps: "Steps to reproduce:",
                expected: "Expected:",
                footer: "Sent by the coding agent in the sandbox of the account \u{201c}{account}\u{201d} with Claude Manager's built-in cm-feedback tool.",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_model::redact::{Known, REPORT_LINE_CHARS};
    use serde_json::json;

    use super::*;

    fn valid() -> Value {
        json!({"kind": "bug", "summary": "Browser MCP fails", "details": "It says ECONNRESET."})
    }

    fn with(field: &str, value: Value) -> Value {
        let mut arguments = valid();
        arguments[field] = value;
        arguments
    }

    #[test]
    fn reads_a_minimal_report_with_kind_dependent_logs() {
        let request = parse(valid(), "/home/me").unwrap();
        assert_eq!(request.kind, FeedbackKind::Bug);
        assert!(
            request.include_logs,
            "bug reports carry logs unless told not to"
        );
        assert!(request.screenshots.is_empty());
        let suggestion = parse(with("kind", json!("suggestion")), "/").unwrap();
        assert!(
            !suggestion.include_logs,
            "suggestions carry none unless asked"
        );
        let asked = parse(
            json!({"kind": "suggestion", "summary": "s", "details": "d", "include_logs": true}),
            "/",
        )
        .unwrap();
        assert!(asked.include_logs);
    }

    #[test]
    fn refuses_what_does_not_fit() {
        let cases = [
            (with("kind", json!("question")), "kind"),
            (with("summary", json!("")), "summary"),
            (with("summary", json!("two\nlines")), "summary"),
            (with("summary", json!("x".repeat(121))), "summary"),
            (with("details", json!("   ")), "details"),
            (with("details", json!("y".repeat(8001))), "details"),
            (with("details", json!("bell\u{7}")), "control"),
            (with("steps", json!("z".repeat(4001))), "steps"),
            (with("expected", json!("e".repeat(2001))), "expected"),
            (with("screenshots", json!(vec!["a.png"; 7])), "at most 6"),
            (with("screenshots", json!(["~/shot.png"])), "absolute"),
            (with("screenshots", json!(["/tmp/notes.txt"])), "PNG, JPEG"),
            (with("screenshots", json!(["/tmp/x\n.png"])), "absolute"),
            (with("include_logs", json!("yes")), "not valid"),
            (with("extra", json!(1)), "not valid"),
            (json!({"kind": "bug", "summary": "s"}), "details"),
        ];
        for (arguments, expected) in cases {
            let error = parse(arguments.clone(), "/home/me").unwrap_err();
            assert!(error.contains(expected), "{arguments}: {error}");
        }
    }

    #[test]
    fn screenshot_paths_become_absolute_and_clean() {
        let request = parse(
            with(
                "screenshots",
                json!([
                    "shots/a.PNG",
                    "/tmp/../tmp/./b.webp",
                    "../c.jpeg",
                    "shots/a.PNG"
                ]),
            ),
            "/home/me/project/",
        )
        .unwrap();
        assert_eq!(
            request.screenshots,
            [
                "/home/me/project/shots/a.PNG",
                "/tmp/b.webp",
                "/home/me/c.jpeg"
            ]
        );
    }

    #[test]
    fn the_once_a_day_key_ignores_case_and_spacing() {
        let first = parse(with("summary", json!("Browser  MCP fails")), "/").unwrap();
        let second = parse(with("summary", json!(" browser mcp FAILS ")), "/").unwrap();
        let other = parse(with("summary", json!("Browser MCP hangs")), "/").unwrap();
        assert_eq!(first.summary_key(), second.summary_key());
        assert_ne!(first.summary_key(), other.summary_key());
        assert_eq!(first.summary_key().len(), 64);
    }

    #[test]
    fn composes_masked_text_with_headings_in_the_app_language() {
        let request = parse(
            json!({
                "kind": "bug",
                "summary": "Proxy corp-gw.example.test refuses sk-ant-api03-abcdefghijklmnopqrstuv",
                "details": "Bearer abcdefghijklmnop1234567890 failed at /Users/me/work",
                "steps": "1. Start\n2. Wait",
                "expected": "It connects",
            }),
            "/",
        )
        .unwrap();
        let known = Known {
            own_email: None,
            homes: vec!["/Users/me".into()],
            hidden: vec!["corp-gw.example.test".into()],
        };
        let scrubber = Scrubber::new(&known, REPORT_LINE_CHARS);
        let (title, description) = request.compose(&scrubber, Language::ZhTw, "Work");
        assert!(!title.contains("corp-gw"), "{title}");
        assert!(!title.contains("abcdefghijklmnopqrstuv"), "{title}");
        assert!(title.chars().count() <= MAX_FEEDBACK_TITLE);
        assert!(
            !description.contains("abcdefghijklmnop1234567890"),
            "{description}"
        );
        assert!(description.contains("~/work"), "{description}");
        assert!(
            description.contains("重現步驟：\n1. Start\n2. Wait"),
            "{description}"
        );
        assert!(
            description.contains("預期結果：\nIt connects"),
            "{description}"
        );
        assert!(description.ends_with(
            "帳號「Work」沙箱裡的程式助手透過 Claude Manager 內建的 cm-feedback 工具送出。"
        ));
        let (_, english) = request.compose(&scrubber, Language::En, "Work");
        assert!(english.contains("Steps to reproduce:"), "{english}");
    }
}
