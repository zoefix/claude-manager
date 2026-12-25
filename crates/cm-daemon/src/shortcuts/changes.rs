//! Changing the links and the shell startup file. Blocking; callers hold the shortcuts lock.

use std::path::{Path, PathBuf};

use cm_model::{InstanceId, ManagerName, Provider, ShortcutPreferences, Slot};
use cm_platform::{
    LinkChange, LinkStatus, LinkTarget, add_path_block, check_link_dir, check_shell_file,
    command_names_in, command_path, install_link, link_status, login_shell, prepare_link_dir,
    remove_link, remove_path_block,
};
use cm_proto::{ApiError, ShortcutStatus};

use super::errors::{conflict, dir_error, link_error, shell_file_error};
use super::path_line::{old_path_block, plan_path_change};
use super::report::{self, Overview, Probe, Wanted, same_dir};
use crate::errors::{Chain, internal};

/// Everything the work needs, gathered beforehand.
pub(super) struct Context {
    pub(super) home: PathBuf,
    /// The configured shell; the login shell when `None`.
    pub(super) shell: Option<PathBuf>,
    pub(super) program: PathBuf,
    pub(super) installed: Option<ShortcutPreferences>,
    pub(super) accounts: Vec<Account>,
    pub(super) default_dir: PathBuf,
}

/// An account and the commands that open it.
pub(super) struct Account {
    pub(super) id: InstanceId,
    pub(super) slot: Slot,
    pub(super) commands: Vec<String>,
}

impl Context {
    fn shell(&self) -> Option<PathBuf> {
        self.shell.clone().or_else(login_shell)
    }

    fn current_dir(&self) -> PathBuf {
        self.installed.as_ref().map_or_else(
            || self.default_dir.clone(),
            |installed| installed.dir.clone().into(),
        )
    }

    /// The program, and where it was when the links were made.
    fn target(&self) -> LinkTarget<'_> {
        LinkTarget {
            program: &self.program,
            previous: self
                .installed
                .as_ref()
                .and_then(|installed| installed.program.as_deref())
                .map(Path::new),
        }
    }

    /// Both possible manager names, so the choice between them can be made from one answer.
    fn ask(&self, shell: Option<&Path>) -> Probe {
        let commands = self.accounts.iter().flat_map(|account| &account.commands);
        let names: Vec<&str> = ManagerName::ALL
            .iter()
            .map(|name| name.as_str())
            .chain(commands.map(String::as_str))
            .collect();
        report::ask_shell(shell, &self.home, &names)
    }

    fn wanted(&self, manager: ManagerName) -> Vec<Wanted> {
        let accounts = self.accounts.iter().flat_map(|account| {
            account.commands.iter().map(|command| Wanted {
                name: command.clone(),
                instance: Some(account.id),
            })
        });
        std::iter::once(Wanted {
            name: manager.as_str().to_owned(),
            instance: None,
        })
        .chain(accounts)
        .collect()
    }
}

pub(super) fn status(context: &Context) -> ShortcutStatus {
    let shell = context.shell();
    let dir = context.current_dir();
    let probe = context.ask(shell.as_deref());
    let target = context.target();
    let manager = report::manager_name(context.installed.as_ref(), &dir, target, &probe);
    let overview = Overview {
        installed: context.installed.as_ref(),
        dir: &dir,
        manager,
        shell: shell.as_deref(),
        target,
    };
    report::status(&overview, &context.wanted(manager), &probe)
}

/// Links every command in `dir` (by default where they are installed, else the profile's
/// standard folder) and returns the state to record. Everything is checked before anything
/// changes; the new install is complete before an earlier one elsewhere is taken down, and a
/// failure part way removes the links it had just made.
pub(super) fn install(
    context: &Context,
    dir: Option<PathBuf>,
    add_to_path: bool,
) -> Result<ShortcutPreferences, ApiError> {
    if !context.program.is_file() {
        return Err(ApiError::internal(
            "the cm program next to the background service is missing",
        ));
    }
    let home = &context.home;
    let target = context.target();
    let dir = dir.unwrap_or_else(|| context.current_dir());
    let previous = context.installed.as_ref();
    let kept = previous.filter(|previous| same_dir(Path::new(&previous.dir), &dir));
    let moved_from = previous.filter(|_| kept.is_none());
    let shell = context.shell();
    let probe = context.ask(shell.as_deref());
    let manager = report::manager_name(kept, &dir, target, &probe);
    let wanted = context.wanted(manager);

    check_link_dir(&dir).map_err(|error| dir_error(&error, home))?;
    check_conflicts(&dir, target, &wanted, home)?;
    let is_on_path = probe
        .as_ref()
        .is_ok_and(|report| report::is_on_path(report, &dir));
    let new_block = if add_to_path && !is_on_path {
        Some(plan_path_change(home, shell.as_deref(), &probe, &dir)?)
    } else {
        None
    };
    // The block added earlier goes when the folder moves or the block moves to another file.
    let old_block = previous
        .and_then(|previous| {
            previous
                .rc_file
                .as_deref()
                .map(|file| (previous, PathBuf::from(file)))
        })
        .filter(|(_, file)| {
            moved_from.is_some() || new_block.as_ref().is_some_and(|block| block.file != *file)
        });
    if let Some((previous, file)) = &old_block {
        check_shell_file(file, home)
            .map_err(|error| shell_file_error(&error, file, Path::new(&previous.dir), home))?;
    }

    prepare_link_dir(&dir).map_err(|error| dir_error(&error, home))?;
    let mut created = Vec::new();
    for wanted in &wanted {
        let link = command_path(&dir, &wanted.name);
        match install_link(&link, target) {
            Ok(LinkChange::Unchanged) => {}
            Ok(LinkChange::Created) => created.push(link),
            Ok(LinkChange::Repaired) => {
                tracing::info!(command = %wanted.name, "repaired a terminal command");
            }
            Err(error) => {
                undo(&created, target);
                return Err(link_error(error, &wanted.name, home));
            }
        }
    }
    let mut rc_file = kept.and_then(|kept| kept.rc_file.clone());
    let mut rc_file_created = kept.is_some_and(|kept| kept.rc_file_created);
    if let Some(change) = &new_block {
        let is_created = match add_path_block(&change.file, &change.block, home) {
            Ok(is_created) => is_created,
            Err(error) => {
                undo(&created, target);
                return Err(shell_file_error(&error, &change.file, &dir, home));
            }
        };
        let file = change.file.display().to_string();
        // A file Claude Manager created stays its own, whichever block it holds now.
        let was_created = previous.is_some_and(|previous| {
            previous.rc_file.as_ref() == Some(&file) && previous.rc_file_created
        });
        rc_file = Some(file);
        rc_file_created = is_created || was_created;
        tracing::info!(file = %change.file.display(), "added the commands' folder to PATH");
    }

    if let Some((previous, file)) = &old_block {
        let block = old_path_block(file, Path::new(&previous.dir), home);
        let delete_if_empty = previous.rc_file_created && rc_file.as_deref() != file.to_str();
        if let Err(error) = remove_path_block(file, &block, home, delete_if_empty) {
            // The new install works already; the old line only names a folder now empty.
            tracing::warn!(error = %Chain(&error), "could not remove an earlier PATH line");
        }
    }
    if let Some(previous) = moved_from
        && let Err(error) = remove_links(Path::new(&previous.dir), target, &[], home)
    {
        tracing::warn!(code = %error.code, "could not remove the commands from their earlier folder");
    }
    remove_unwanted(&dir, target, &wanted, home);
    Ok(ShortcutPreferences {
        dir: dir.display().to_string(),
        name_for_cm: manager,
        rc_file,
        rc_file_created,
        program: Some(context.program.display().to_string()),
    })
}

/// Removes Claude Manager's links and its `PATH` block, and nothing else.
pub(super) fn uninstall(context: &Context) -> Result<(), ApiError> {
    match &context.installed {
        Some(installed) => remove_installed(context, installed),
        // Nothing is recorded; tidy up the standard folder anyway.
        None => remove_links(&context.default_dir, context.target(), &[], &context.home),
    }
}

/// Brings the links in line with the accounts and the program's current place, for example
/// after the app moved. Returns the state to record when the program's place changed.
/// Problems are logged; nothing is replaced that Claude Manager did not make.
pub(super) fn repair(context: &Context) -> Option<ShortcutPreferences> {
    let installed = context.installed.as_ref()?;
    let dir = PathBuf::from(&installed.dir);
    if let Err(error) = prepare_link_dir(&dir) {
        tracing::warn!(error = %Chain(&error), "could not repair the terminal commands");
        return None;
    }
    let target = context.target();
    let wanted = context.wanted(installed.name_for_cm);
    for wanted in &wanted {
        link_quietly(&command_path(&dir, &wanted.name), target);
    }
    remove_unwanted(&dir, target, &wanted, &context.home);
    let program = context.program.display().to_string();
    // Keep the earlier place on record while any link still points there, so a later repair
    // can still recognize it.
    let is_settled = wanted
        .iter()
        .all(|wanted| link_status(&command_path(&dir, &wanted.name), target) != LinkStatus::Stale);
    (is_settled && installed.program.as_deref() != Some(program.as_str())).then(|| {
        ShortcutPreferences {
            program: Some(program),
            ..installed.clone()
        }
    })
}

/// Links the commands that open the account in `slot` and removes its others, all of them once
/// it is gone, when the commands are installed.
pub(super) fn follow_account(context: &Context, slot: Slot) {
    let Some(installed) = &context.installed else {
        return;
    };
    let dir = Path::new(&installed.dir);
    let account = context.accounts.iter().find(|account| account.slot == slot);
    let wanted = account.map_or(&[][..], |account| &account.commands);
    for name in Provider::ALL.map(|provider| slot.command(provider)) {
        let link = command_path(dir, &name);
        if !wanted.contains(&name) {
            if let Err(error) = remove_link(&link, context.target()) {
                tracing::warn!(error = %Chain(&error), "could not remove a terminal command");
            }
            continue;
        }
        match check_link_dir(dir) {
            Ok(()) => link_quietly(&link, context.target()),
            Err(error) => {
                tracing::warn!(error = %Chain(&error), "could not link an account's command");
            }
        }
    }
}

fn link_quietly(link: &Path, target: LinkTarget<'_>) {
    match install_link(link, target) {
        Ok(LinkChange::Unchanged) => {}
        Ok(change) => tracing::info!(link = %link.display(), ?change, "linked a terminal command"),
        Err(error) => tracing::warn!(error = %Chain(&error), "could not link a terminal command"),
    }
}

/// Removes links that were just made, after a later step failed.
fn undo(created: &[PathBuf], target: LinkTarget<'_>) {
    for link in created {
        if let Err(error) = remove_link(link, target) {
            tracing::warn!(error = %Chain(&error), "could not take back a new terminal command");
        }
    }
}

/// The `PATH` block and the links of an install. The startup file goes first: it is the part
/// that may be refused, and then nothing has changed yet.
fn remove_installed(context: &Context, installed: &ShortcutPreferences) -> Result<(), ApiError> {
    let dir = Path::new(&installed.dir);
    if let Some(file) = &installed.rc_file {
        let file = Path::new(file);
        let block = old_path_block(file, dir, &context.home);
        let is_removed = remove_path_block(file, &block, &context.home, installed.rc_file_created)
            .map_err(|error| shell_file_error(&error, file, dir, &context.home))?;
        if is_removed {
            tracing::info!(file = %file.display(), "removed the commands' folder from PATH");
        }
    }
    remove_links(dir, context.target(), &[], &context.home)
}

/// Removes Claude Manager's links in `dir` except those in `keep`.
fn remove_links(
    dir: &Path,
    target: LinkTarget<'_>,
    keep: &[Wanted],
    home: &Path,
) -> Result<(), ApiError> {
    let names = match command_names_in(dir) {
        Ok(names) => names,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(internal("could not list the terminal commands", &error)),
    };
    for name in names {
        if keep.iter().any(|wanted| wanted.name == name) {
            continue;
        }
        match remove_link(&command_path(dir, &name), target) {
            Ok(true) => tracing::info!(command = %name, "removed a terminal command"),
            Ok(false) => {}
            Err(error) => return Err(link_error(error, &name, home)),
        }
    }
    Ok(())
}

fn remove_unwanted(dir: &Path, target: LinkTarget<'_>, wanted: &[Wanted], home: &Path) {
    if let Err(error) = remove_links(dir, target, wanted, home) {
        tracing::warn!(code = %error.code, "could not remove an old terminal command");
    }
}

fn check_conflicts(
    dir: &Path,
    target: LinkTarget<'_>,
    wanted: &[Wanted],
    home: &Path,
) -> Result<(), ApiError> {
    let conflicts: Vec<&str> = wanted
        .iter()
        .filter(|wanted| {
            link_status(&command_path(dir, &wanted.name), target) == LinkStatus::Foreign
        })
        .map(|wanted| wanted.name.as_str())
        .collect();
    match conflicts.first() {
        None => Ok(()),
        Some(first) => Err(conflict(first, &command_path(dir, first), home)
            .with_param("commands", conflicts.join(", "))),
    }
}
