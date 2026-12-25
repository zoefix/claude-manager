use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_proto::method;
use cm_proto::{
    ApiError, FolderTarget, FolderView, InstanceTarget, InstanceView, SetFolderReadOnly,
};

use super::sharing;
use crate::app::{App, Failure};
use crate::cli::FolderCommand;
use crate::labels;
use crate::output::{Table, home_relative, print_json, shown_path};
use crate::terminal::ScratchLines;

pub(crate) async fn run(app: &mut App, command: FolderCommand) -> Result<i32, Failure> {
    match command {
        FolderCommand::List { json } => list(app, json).await,
        FolderCommand::Add {
            path,
            accounts,
            replace,
        } => add(app, &path, accounts, replace).await,
        FolderCommand::Remove { path } => remove(app, &path).await,
        FolderCommand::ReadOnly { path, account, off } => {
            read_only(app, &path, &account, !off).await
        }
    }
}

async fn list(app: &mut App, json: bool) -> Result<i32, Failure> {
    let folders = app.call::<method::FolderList>(()).await?;
    if json {
        print_json(&folders)?;
        return Ok(0);
    }
    let instances = app.call::<method::InstanceList>(()).await?;
    let texts = app.texts();
    if folders.is_empty() {
        println!("{}", texts.get("folder.none"));
        return Ok(0);
    }
    let headers = [
        "folder.path",
        "folder.accounts",
        "folder.read_only",
        "folder.status",
    ]
    .iter()
    .map(|key| texts.get(key).to_owned())
    .collect();
    let mut table = Table::new(headers);
    for folder in &folders {
        let accounts = commands(&instances, &folder.instances);
        let read_only = commands(&instances, &folder.read_only);
        let or_dash = |text: String| {
            if text.is_empty() {
                "—".to_owned()
            } else {
                text
            }
        };
        table.push(vec![
            folder.path.clone(),
            or_dash(accounts),
            or_dash(read_only),
            labels::folder_state(texts, folder.state).to_owned(),
        ]);
    }
    anstream::print!("{}", table.render());
    Ok(0)
}

/// Without `--account`, shares with every account.
async fn add(
    app: &mut App,
    path: &Path,
    accounts: Vec<String>,
    replace: bool,
) -> Result<i32, Failure> {
    let accounts = if accounts.is_empty() {
        let instances = app.call::<method::InstanceList>(()).await?;
        instances
            .iter()
            .map(|view| view.instance.id.to_string())
            .collect()
    } else {
        accounts
    };
    if accounts.is_empty() {
        return Err(Failure::Message(
            app.texts().get("folder.no_accounts").to_owned(),
        ));
    }
    let requested = absolute(path)?;
    let before = app.call::<method::FolderList>(()).await?;
    // The questions stay on screen: what was shared is the command's result.
    let folder = sharing::share(
        app,
        requested.to_string_lossy().into_owned(),
        accounts,
        replace,
        &mut ScratchLines::default(),
    )
    .await?;
    let after = app.call::<method::FolderList>(()).await?;
    let replaced: Vec<&str> = before
        .iter()
        .filter(|old| !after.iter().any(|current| current.id == old.id))
        .map(|old| old.path.as_str())
        .collect();
    let instances = app.call::<method::InstanceList>(()).await?;
    let texts = app.texts();
    let accounts = commands(&instances, &folder.instances);
    if is_same_folder(&requested, &folder.path) {
        println!(
            "{}",
            texts.format(
                "folder.added",
                &[("path", &shown_path(&folder.path)), ("accounts", &accounts)]
            )
        );
    } else {
        println!(
            "{}",
            texts.format(
                "folder.covered",
                &[
                    ("path", &home_relative(&requested.to_string_lossy())),
                    ("folder", &home_relative(&folder.path)),
                    ("accounts", &accounts)
                ]
            )
        );
    }
    if !replaced.is_empty() {
        println!(
            "{}",
            texts.format("folder.replaced", &[("folders", &replaced.join(", "))])
        );
    }
    Ok(0)
}

/// Whether the folder that was shared is the one asked for, rather than one around it.
fn is_same_folder(requested: &Path, shared: &str) -> bool {
    let resolved = std::fs::canonicalize(requested).unwrap_or_else(|_| requested.to_owned());
    [requested, resolved.as_path()]
        .iter()
        .any(|candidate| candidate.to_string_lossy().eq_ignore_ascii_case(shared))
}

async fn remove(app: &mut App, path: &Path) -> Result<i32, Failure> {
    let folder = find(app, path).await?;
    app.call::<method::FolderRemove>(FolderTarget { id: folder.id })
        .await?;
    println!(
        "{}",
        app.texts()
            .format("folder.removed", &[("path", &folder.path)])
    );
    Ok(0)
}

/// Lets `account` only read the folder, or change it again.
async fn read_only(
    app: &mut App,
    path: &Path,
    account: &str,
    read_only: bool,
) -> Result<i32, Failure> {
    let folder = find(app, path).await?;
    let instance = app
        .call::<method::InstanceGet>(InstanceTarget {
            instance: account.to_owned(),
        })
        .await?
        .instance;
    let folder = app
        .call::<method::FolderSetReadOnly>(SetFolderReadOnly {
            id: folder.id,
            instance: instance.id,
            read_only,
        })
        .await?;
    let key = if read_only {
        "folder.read_only_set"
    } else {
        "folder.read_only_off"
    };
    let message = app.texts().format(
        key,
        &[("path", &folder.path), ("command", &instance.command())],
    );
    println!("{message}");
    Ok(0)
}

/// The shared folder at `path`, as the user typed it or as it resolves.
async fn find(app: &mut App, path: &Path) -> Result<FolderView, Failure> {
    let wanted = absolute(path)?;
    let resolved = std::fs::canonicalize(&wanted).unwrap_or_else(|_| wanted.clone());
    let folders = app.call::<method::FolderList>(()).await?;
    let candidates = [&wanted, &resolved];
    let is_exact = |folder: &&FolderView| {
        candidates
            .iter()
            .any(|candidate| candidate.to_string_lossy() == folder.path)
    };
    // Spelling differences only count when nothing matches exactly: on a case-sensitive
    // volume two shared folders may differ only in case.
    let is_similar = |folder: &&FolderView| {
        candidates.iter().any(|candidate| {
            candidate
                .to_string_lossy()
                .eq_ignore_ascii_case(&folder.path)
        })
    };
    let found = folders
        .iter()
        .find(is_exact)
        .or_else(|| folders.iter().find(is_similar));
    found
        .cloned()
        .ok_or_else(|| Failure::Api(ApiError::not_found("folder", wanted.display())))
}

/// The commands of the accounts in `ids`, in account order.
fn commands(instances: &[InstanceView], ids: &[InstanceId]) -> String {
    instances
        .iter()
        .filter(|view| ids.contains(&view.instance.id))
        .map(|view| view.instance.command())
        .collect::<Vec<_>>()
        .join(", ")
}

fn absolute(path: &Path) -> Result<PathBuf, Failure> {
    if path.is_absolute() {
        return Ok(path.to_owned());
    }
    let cwd = std::env::current_dir()
        .map_err(|error| Failure::Api(ApiError::invalid_request(error.to_string())))?;
    Ok(cwd.join(path))
}
