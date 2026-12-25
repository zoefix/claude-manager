//! What a backup holds and what a restore did, as shown in the terminal.

use cm_model::{Provider, Slot};
use cm_proto::{BackupSummary, RestoreReport, RestoredAccount, RestoredFolderState};
use jiff::tz::TimeZone;

use crate::i18n::Texts;
use crate::labels;
use crate::output::{DIM, Table, WARN, home_relative};

pub(super) fn print_summary(texts: Texts, summary: &BackupSummary) {
    let made = summary
        .created_at
        .to_zoned(TimeZone::system())
        .strftime("%Y-%m-%d %H:%M")
        .to_string();
    println!(
        "{}",
        texts.format(
            "backup.made",
            &[("time", &made), ("version", &summary.app_version)]
        )
    );
    if summary.accounts.is_empty() {
        println!("{}", texts.get("backup.no_accounts"));
    } else {
        let mut table = Table::new(headers(
            texts,
            &["list.command", "list.account", "list.proxy"],
        ));
        for account in &summary.accounts {
            table.push(vec![
                command(account.slot, account.has_claude),
                account.name.to_string(),
                account
                    .proxy_name
                    .as_ref()
                    .map_or_else(|| "—".to_owned(), ToString::to_string),
            ]);
        }
        anstream::print!("{}", table.render());
    }
    let proxies = if summary.has_credentials {
        "backup.proxies_with_passwords"
    } else {
        "backup.proxies"
    };
    println!("{}", texts.format(proxies, &[("count", &summary.proxies)]));
    println!(
        "{}",
        texts.format("backup.folders", &[("count", &summary.folders)])
    );
}

pub(super) fn print_report(texts: Texts, report: &RestoreReport) {
    println!("{}", texts.get("backup.restored"));
    if !report.accounts.is_empty() {
        let mut table = Table::new(headers(
            texts,
            &["list.command", "list.account", "backup.note"],
        ));
        for account in &report.accounts {
            table.push(vec![
                command(account.slot, account.has_claude),
                account.name.to_string(),
                notes(texts, account),
            ]);
        }
        anstream::print!("{}", table.render());
    }
    for proxy in &report.proxies {
        if let Some(backup_name) = &proxy.backup_name {
            let renamed = texts.format(
                "backup.proxy.renamed",
                &[("name", &proxy.name), ("backup", backup_name)],
            );
            println!("{renamed}");
        }
    }
    let unusable: Vec<_> = report
        .folders
        .iter()
        .filter(|folder| folder.state != RestoredFolderState::Ok)
        .collect();
    if !unusable.is_empty() {
        anstream::println!("{WARN}{}{WARN:#}", texts.get("backup.folders_attention"));
        let mut table = Table::new(headers(texts, &["folder.path", "folder.status"]));
        for folder in unusable {
            table.push(vec![
                home_relative(&folder.path),
                labels::restored_folder_state(texts, folder.state).to_owned(),
            ]);
        }
        anstream::print!("{}", table.render());
    }
    if report.accounts.iter().any(|account| account.is_new) {
        anstream::println!("{DIM}{}{DIM:#}", texts.get("backup.new_accounts"));
    }
}

/// The command an account goes by, which `Instance::command` says of one that is here.
fn command(slot: Slot, has_claude: bool) -> String {
    slot.command(if has_claude {
        Provider::Claude
    } else {
        Provider::Codex
    })
}

/// What changed for an account on its way back.
fn notes(texts: Texts, account: &RestoredAccount) -> String {
    let mut notes = Vec::new();
    if account.is_new {
        notes.push(texts.get("backup.account.new").to_owned());
    }
    if let Some(slot) = account.backup_slot {
        let command = command(slot, account.has_claude);
        notes.push(texts.format("backup.account.slot", &[("command", &command)]));
    }
    if let Some(name) = &account.backup_name {
        notes.push(texts.format("backup.account.name", &[("name", name)]));
    }
    if notes.is_empty() {
        "—".to_owned()
    } else {
        notes.join(texts.get("backup.note_separator"))
    }
}

fn headers(texts: Texts, keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| texts.get(key).to_owned()).collect()
}
