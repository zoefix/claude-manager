//! The computer beside its conversations, as a phone sees it: its name, its accounts and their
//! pictures, and the folders a new conversation may start in. Paths stay here: a phone names a
//! folder by the id this side gave it, and an account by its id.

use async_trait::async_trait;
use cm_chat_proto::InstanceId;
use cm_model::Provider;
use cm_remote::api::{Account, ComputerEvent};
use tokio::sync::broadcast;

/// A folder to offer, with the path only the computer keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OfferedFolder {
    /// 1–64 of `[A-Za-z0-9_-]`.
    pub(crate) id: String,
    pub(crate) name: String,
    /// Where it is, to show: `~/Developer`.
    pub(crate) location: String,
    pub(crate) is_read_only: bool,
    /// The path a conversation starts in; never sent to a phone.
    pub(crate) path: String,
    /// The account's own folder: a phone names it "this computer" in its own language.
    pub(crate) is_account_folder: bool,
}

#[async_trait]
pub(crate) trait Machine: Send + Sync {
    /// As a phone may show it.
    fn name(&self) -> String;
    async fn accounts(&self) -> Result<Vec<Account>, cm_proto::ApiError>;
    /// The accounts as they stand since they were read last; `None` when nothing was read yet.
    fn known(&self) -> Option<Vec<Account>>;
    fn account(&self, account: InstanceId) -> Option<Account> {
        let mut known = self.known()?.into_iter();
        known.find(|known| known.id == account)
    }
    /// The account's name, from what was read last.
    fn account_name(&self, account: InstanceId) -> Option<String> {
        self.account(account).map(|account| account.name)
    }
    /// Whether the account exists, from what was read last; `None` when nothing was read yet.
    fn has_account(&self, account: InstanceId) -> Option<bool> {
        let known = self.known()?;
        Some(known.iter().any(|known| known.id == account))
    }
    /// Starts the account's Linux environment; the answer is the account as it then stands.
    async fn start_account(&self, account: InstanceId) -> Result<Account, cm_proto::ApiError>;
    /// Where `account` may start a conversation, most recently used first.
    async fn folders(&self, account: InstanceId) -> Result<Vec<OfferedFolder>, cm_proto::ApiError>;
    /// What a new conversation of `account` with `provider` may start with. Models it does not
    /// list are not taken; without a default mode, a phone without full access starts in the
    /// provider's default.
    fn options(&self, account: InstanceId, provider: Provider) -> cm_remote::api::AccountOptions;
    /// What a new conversation of `account` with `provider` may name as its model: what `options`
    /// lists and any earlier model it leaves out, each by its id and by its full name.
    fn models_taken(&self, account: InstanceId, provider: Provider) -> Vec<String> {
        super::model_names::taken_by(self.options(account, provider).models)
    }
    /// The account's picture made small for a phone; `None` when it has none, or it cannot be
    /// read now.
    async fn avatar(
        &self,
        account: InstanceId,
    ) -> Result<Option<crate::avatar::phone::Small>, cm_proto::ApiError>;
    /// Accounts changing, recent conversations changing and the computer renamed.
    fn changes(&self) -> broadcast::Receiver<ComputerEvent>;
}

/// The daemon's own accounts and folders.
#[path = "machine_daemon.rs"]
pub(crate) mod daemon;

/// The last part of a path, as a folder's name.
pub(crate) fn folder_name(path: &str) -> String {
    let name = path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path);
    let fitted = cm_remote::fit_text(name, cm_remote::MAX_NAME_LEN);
    if fitted.is_empty() {
        "Folder".to_owned()
    } else {
        fitted
    }
}

/// What a phone calls the account's own folder, in its language (as its notifications go).
pub(crate) fn this_computer(language: Option<&str>) -> &'static str {
    let tag = language.unwrap_or_default().to_ascii_lowercase();
    let mut parts = tag.split(['-', '_']);
    match parts.next() {
        Some("zh") => {
            let is_traditional = parts.any(|part| matches!(part, "hant" | "tw" | "hk" | "mo"));
            if is_traditional {
                "這臺電腦"
            } else {
                "这台电脑"
            }
        }
        Some("ja") => "このコンピュータ",
        _ => "This computer",
    }
}

/// A path to show, with the home folder written as `~`.
pub(crate) fn shown_location(path: &str, home: &std::path::Path) -> String {
    let home = home.to_string_lossy();
    let shown = match path.strip_prefix(home.as_ref()) {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => format!("~{rest}"),
        _ => path.to_owned(),
    };
    cm_remote::fit_text(&shown, 256)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_places_folders_without_the_home_path() {
        assert_eq!(folder_name("/Users/me/Developer/app/"), "app");
        assert_eq!(folder_name("C:\\work\\site"), "site");
        let home = std::path::Path::new("/Users/me");
        assert_eq!(shown_location("/Users/me/Developer", home), "~/Developer");
        assert_eq!(shown_location("/Users/mey/x", home), "/Users/mey/x");
        assert_eq!(shown_location("/Users/me", home), "~");
    }

    #[test]
    fn names_the_accounts_own_folder_in_the_phones_language() {
        assert_eq!(this_computer(Some("zh-Hant-TW")), "這臺電腦");
        assert_eq!(this_computer(Some("zh-TW")), "這臺電腦");
        assert_eq!(this_computer(Some("zh-Hans")), "这台电脑");
        assert_eq!(this_computer(Some("ja-JP")), "このコンピュータ");
        assert_eq!(this_computer(Some("fr")), "This computer");
        assert_eq!(this_computer(None), "This computer");
    }
}
