//! Sending Claude's report the way the report form sends the person's: the same gathering and
//! cleaning, the files the form would pick for a bug about this account (everything but raw
//! crash dumps and other accounts' files), the same packing and upload, as the signed-in
//! person. Each report gathers into a folder of its own next to the form's drafts and removes
//! it when done; the form's drafts are never touched.

use std::sync::Weak;

use async_trait::async_trait;
use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode, FeedbackItem, FeedbackItemKind, FeedbackKind};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::super::deliver::{self, Plan};
use super::super::stage::{self, Staged};
use super::super::upload::{self, AccountRef, NewReport, SystemRef};
use super::super::{gather, known, pack, system};
use super::limits::when;
use super::{Context, Delivered, Outgoing, Pipeline, SERVER_ID};
use crate::daemon::Daemon;

pub(crate) struct DaemonPipeline {
    daemon: Weak<Daemon>,
}

impl DaemonPipeline {
    pub(crate) fn new(daemon: Weak<Daemon>) -> Self {
        Self { daemon }
    }

    fn daemon(&self) -> Result<std::sync::Arc<Daemon>, String> {
        self.daemon
            .upgrade()
            .ok_or_else(|| "Claude Manager is stopping; the report was not sent".to_owned())
    }
}

#[async_trait]
impl Pipeline for DaemonPipeline {
    async fn refusal(&self, instance: InstanceId) -> Option<String> {
        let daemon = match self.daemon() {
            Ok(daemon) => daemon,
            Err(error) => return Some(error),
        };
        if !daemon.auth.is_signed_in() {
            return Some(signed_out());
        }
        let disabled = daemon.store.call(|store| store.mcp_disabled()).await;
        match disabled {
            Ok(rows)
                if rows
                    .iter()
                    .any(|row| row.server == SERVER_ID && row.instance == instance) =>
            {
                Some("the user turned this tool off for this account in Claude Manager".into())
            }
            Ok(_) => None,
            Err(_) => Some("Claude Manager could not read its settings; try again later".into()),
        }
    }

    async fn context(&self, instance: InstanceId) -> Result<Context, String> {
        let daemon = self.daemon()?;
        let account = daemon
            .store
            .call(move |store| store.instance(instance))
            .await
            .ok()
            .flatten()
            .map(|found| found.name.as_str().to_owned())
            .ok_or("the account no longer exists in Claude Manager")?;
        Ok(Context {
            known: known::gather(&daemon).await,
            language: daemon.language(),
            account,
        })
    }

    async fn deliver(&self, outgoing: Outgoing) -> Result<Delivered, String> {
        let daemon = self.daemon()?;
        if !daemon.auth.is_signed_in() {
            return Err(signed_out());
        }
        let label = format!("claude-{}", uuid::Uuid::new_v4());
        let dir = daemon.feedback.root.join(&label);
        let delivered = send(&daemon, &label, &dir, outgoing).await;
        super::super::remove_dir_later(dir).await;
        delivered.map_err(|error| explain(&error))
    }
}

async fn send(
    daemon: &Daemon,
    label: &str,
    dir: &std::path::Path,
    outgoing: Outgoing,
) -> Result<Delivered, ApiError> {
    let staged = if outgoing.include_logs {
        let summary = format!(
            "Sent by the coding agent in the Linux of the account \"{}\" with the built-in cm-feedback tool.\nClaude Manager {} · protocol {}\n",
            outgoing.account,
            cm_proto::VERSION,
            cm_proto::PROTOCOL_VERSION
        );
        gather::gather(daemon, summary, dir).await?
    } else {
        let target = dir.to_owned();
        tokio::task::spawn_blocking(move || gather::make_dir(&target))
            .await
            .map_err(|_| ApiError::internal("the report's folder could not be made"))??;
        Vec::new()
    };
    let chosen: Vec<&Staged> = staged
        .iter()
        .filter(|staged| is_attached(&staged.item, outgoing.instance))
        .collect();
    let mut entries = Vec::new();
    let mut listed = Vec::new();
    let mut counts = cm_model::redact::Counts::default();
    for staged in &chosen {
        counts.merge(&staged.counts);
        listed.push(deliver::listing(staged));
        entries.push(pack::Entry {
            name: staged.item.name.clone(),
            path: staged.path.clone(),
            is_compressed: false,
        });
    }
    let mut pictures = Vec::new();
    for (index, picture) in outgoing.pictures.iter().enumerate() {
        let name = format!("images/{:02}.png", index + 1);
        let images = dir.join("images");
        let file = format!("{:02}.png", index + 1);
        let png = picture.png.clone();
        let path = tokio::task::spawn_blocking(move || stage::write(&images, &file, &png))
            .await
            .map_err(|_| ApiError::internal("a screenshot could not be saved"))?
            .map_err(|_| ApiError::internal("a screenshot could not be saved"))?;
        pictures.push(json!({
            "path": name, "width": picture.width, "height": picture.height,
            "size": picture.png.len(),
        }));
        entries.push(pack::Entry {
            name,
            path,
            is_compressed: true,
        });
    }
    let os = tokio::task::spawn_blocking(cm_platform::os_version)
        .await
        .unwrap_or_default();
    let kind = match outgoing.kind {
        FeedbackKind::Bug => "bug",
        FeedbackKind::Suggestion => "suggestion",
    };
    let mut manifest = pack::manifest_head(kind, &os);
    manifest["items"] = Value::Array(listed);
    manifest["images"] = Value::Array(pictures);
    manifest["redactions"] = deliver::redaction_totals(&counts);
    manifest["sentBy"] = json!({"tool": "cm-feedback", "account": outgoing.instance});
    let report = NewReport {
        kind,
        title: outgoing.title,
        description: outgoing.description,
        account: Some(AccountRef {
            id: outgoing.instance.to_string(),
            name: outgoing.account,
        }),
        system: SystemRef {
            os,
            arch: std::env::consts::ARCH.to_owned(),
            language: system::language(daemon),
        },
        bundle: None,
    };
    let items: Vec<FeedbackItem> = chosen.iter().map(|staged| staged.item.clone()).collect();
    let plan = Plan {
        entries,
        manifest,
        fingerprint: String::new(),
        report,
        dir: dir.to_owned(),
        cancel: CancellationToken::new(),
        sent: None,
    };
    let (result, sent) = deliver::run(daemon, label, plan).await;
    if result.is_err()
        && let Some(remote) = sent.and_then(|sent| sent.remote)
        && !remote.is_complete
    {
        upload::abandon(daemon, &remote.id).await;
    }
    let receipt = result?;
    Ok(Delivered {
        reference: receipt.reference,
        items,
    })
}

/// What the report form attaches for a bug about `instance`: everything but raw crash dumps,
/// and of the accounts' own files only that account's.
fn is_attached(item: &FeedbackItem, instance: InstanceId) -> bool {
    item.kind != FeedbackItemKind::CrashDump && item.instance.is_none_or(|owner| owner == instance)
}

fn signed_out() -> String {
    "nobody is signed in to Claude Manager on this computer, so reports cannot be sent; tell the user to sign in to Claude Manager first".into()
}

/// The refusal as Claude reads it.
fn explain(error: &ApiError) -> String {
    match error.code {
        ErrorCode::AuthRequired => signed_out(),
        ErrorCode::RateLimited => {
            let seconds = error
                .param("retryAfter")
                .and_then(|value| value.parse::<i64>().ok())
                .unwrap_or(3600);
            let now = Timestamp::now();
            format!(
                "the Claude Manager server takes only so many reports from one person a day; the next can be sent after {}. Do not retry before then; tell the user instead.",
                when(now + SignedDuration::from_secs(seconds), now)
            )
        }
        ErrorCode::FeedbackTooLarge => {
            "the report with its logs and screenshots is larger than the server takes; send it again with fewer screenshots, or with include_logs false".into()
        }
        ErrorCode::ServerUnreachable => {
            "the Claude Manager server could not be reached; the report was not sent. Try once more later, or tell the user.".into()
        }
        _ => format!("the report could not be sent: {}", error.message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: FeedbackItemKind, instance: Option<InstanceId>) -> FeedbackItem {
        FeedbackItem {
            name: "x".into(),
            kind,
            size: 1,
            instance,
            date: None,
            process: None,
            truncated: false,
            redactions: 0,
        }
    }

    #[test]
    fn attaches_what_the_form_picks_for_a_bug_about_the_account() {
        let mine = InstanceId::generate();
        let other = InstanceId::generate();
        assert!(is_attached(&item(FeedbackItemKind::DaemonLog, None), mine));
        assert!(is_attached(
            &item(FeedbackItemKind::CrashReport, None),
            mine
        ));
        assert!(is_attached(
            &item(FeedbackItemKind::LinuxConsole, Some(mine)),
            mine
        ));
        assert!(!is_attached(
            &item(FeedbackItemKind::LinuxConsole, Some(other)),
            mine
        ));
        assert!(!is_attached(
            &item(FeedbackItemKind::CrashDump, Some(mine)),
            mine
        ));
    }

    #[test]
    fn server_refusals_read_as_what_to_do() {
        let limited =
            ApiError::new(ErrorCode::RateLimited, "rate limited").with_param("retryAfter", "5400");
        assert!(explain(&limited).contains("in about 90 minutes"));
        assert!(
            explain(&ApiError::new(ErrorCode::AuthRequired, "x"))
                .contains("sign in to Claude Manager")
        );
        assert!(explain(&ApiError::internal("boom")).ends_with("boom"));
    }
}
