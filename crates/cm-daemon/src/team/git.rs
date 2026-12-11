//! The git a task needs, run inside the helper's Linux: the daemon never runs git on this
//! computer against a folder a Linux can write (`docs/git-guard.md`). Output is untrusted
//! and bounded.

use std::path::Path;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{ExitStatus, Program, Signal, TeamChangedFile};

pub(crate) use self::aside::NotBack;
pub(crate) use self::worktrees::{CHECKOUT_WORKERS, Listed, NO_HOOKS, plain};
use super::linux::Linux;
use super::naming::WORKTREES;
use crate::runtime::{SessionInput, SessionOutput};

const LIMIT: Duration = Duration::from_secs(60);
const MAX_OUTPUT: usize = 64 * 1024;
/// A list of every worktree: hundreds, at some 250 bytes each.
const MAX_LISTING: usize = 4 * 1024 * 1024;
const MAX_FILES: usize = 500;
const MAX_PATH_CHARS: usize = 400;

/// Runs git in one account's Linux.
pub(crate) struct Git<'a> {
    pub(crate) linux: &'a dyn Linux,
    pub(crate) account: InstanceId,
    pub(crate) origin: String,
}

pub(crate) struct Ran {
    pub(crate) stdout: String,
    pub(crate) code: Option<i32>,
    pub(crate) stderr: String,
}

/// Why a git command gave no answer.
pub(crate) enum Unran {
    /// It could not run, or git said why it did not do it.
    Failed(String),
    /// It took longer than it may and was stopped.
    TooSlow(String),
}

impl Unran {
    pub(crate) fn into_text(self) -> String {
        match self {
            Self::Failed(text) | Self::TooSlow(text) => text,
        }
    }
}

impl Git<'_> {
    /// Keeps the worktrees out of `git status` when nothing ignores them yet.
    pub(crate) async fn exclude_worktrees(&self, repository: &Path) -> Result<(), String> {
        self.exclude_folder(repository, WORKTREES).await
    }

    /// Keeps `folder` (relative to the repository's top) out of `git status` when nothing
    /// ignores it yet.
    pub(crate) async fn exclude_folder(
        &self,
        repository: &Path,
        folder: &str,
    ) -> Result<(), String> {
        let probe = format!("{folder}/probe");
        let ignored = self
            .run(repository, &["check-ignore", "-q", &probe])
            .await?;
        if ignored.code == Some(0) {
            return Ok(());
        }
        let path = self
            .run(repository, &["rev-parse", "--git-path", "info/exclude"])
            .await?;
        let exclude = path.stdout.trim();
        if path.code != Some(0) || exclude.is_empty() || exclude.contains('\n') {
            return Err("git could not say where the repository's exclude file is".into());
        }
        // The path reaches the script as an argument, never as script text.
        let script = "mkdir -p -- \"$(dirname -- \"$1\")\" && printf '%s\\n' \"$2\" >> \"$1\"";
        let pattern = format!("/{folder}/");
        let argv = ["sh", "-c", script, "sh", exclude, &pattern];
        let ran = self.exec(repository, &argv).await?;
        if ran.code == Some(0) {
            Ok(())
        } else {
            Err(format!("{folder} could not be added to .git/info/exclude"))
        }
    }

    /// Whether git in Linux knows who commits in `worktree` (`user.email` set anywhere).
    pub(crate) async fn has_identity(&self, worktree: &Path) -> bool {
        self.run(worktree, &["config", "--get", "user.email"])
            .await
            .is_ok_and(|ran| ran.code == Some(0) && !ran.stdout.trim().is_empty())
    }

    /// Whether the repository itself says who commits, whoever runs git.
    pub(crate) async fn has_local_identity(&self, worktree: &Path) -> bool {
        self.run(worktree, &["config", "--local", "--get", "user.email"])
            .await
            .is_ok_and(|ran| ran.code == Some(0) && !ran.stdout.trim().is_empty())
    }

    /// Makes a new worktree's `.git` link relative (`gitdir: ../../../.git/worktrees/…`).
    /// Git in Linux writes Linux paths (`/mnt/cm-host/…` on Windows), which git on this
    /// computer cannot follow; both read a relative link from where the file is. Only that one
    /// file of a worktree Claude Manager made changes, and only when it points into the
    /// repository's own `.git/worktrees/`; the back link git keeps stays as git wrote it.
    /// `worktree` and `guest_repository` as Linux sees them.
    pub(crate) async fn relink_worktree(
        &self,
        repository: &Path,
        worktree: &str,
        guest_repository: &str,
    ) -> Result<(), String> {
        if !is_task_worktree(worktree, guest_repository) {
            return Err("the worktree is not one Claude Manager made".into());
        }
        // Paths reach the script as arguments, never as script text.
        let argv = ["sh", "-c", RELINK, "sh", worktree, guest_repository];
        let ran = self.exec(repository, &argv).await?;
        if ran.code == Some(0) {
            Ok(())
        } else {
            Err(failed("linking the worktree", &ran))
        }
    }

    /// The files of `git diff --numstat`'s output.
    pub(crate) fn changed_files(numstat: &str) -> Vec<TeamChangedFile> {
        files(numstat)
    }

    pub(crate) async fn run(&self, cwd: &Path, args: &[&str]) -> Result<Ran, String> {
        self.run_within(cwd, args, LIMIT).await
    }

    /// Like [`Git::run`], given at most `limit`.
    pub(crate) async fn run_within(
        &self,
        cwd: &Path,
        args: &[&str],
        limit: Duration,
    ) -> Result<Ran, String> {
        self.run_with(cwd, args, Vec::new(), limit)
            .await
            .map_err(Unran::into_text)
    }

    /// Like [`Git::run_within`], with `env` added to git's environment (who commits, when git
    /// in Linux does not know).
    pub(crate) async fn run_with(
        &self,
        cwd: &Path,
        args: &[&str],
        env: Vec<(String, String)>,
        limit: Duration,
    ) -> Result<Ran, Unran> {
        let argv: Vec<&str> = std::iter::once("git").chain(args.iter().copied()).collect();
        self.exec_env_within(cwd, &argv, env, limit).await
    }

    /// Like [`Git::run_with`], keeping up to `max` bytes of what it prints.
    pub(crate) async fn run_capped(
        &self,
        cwd: &Path,
        args: &[&str],
        env: Vec<(String, String)>,
        limit: Duration,
        max: usize,
    ) -> Result<Ran, Unran> {
        let argv: Vec<&str> = std::iter::once("git").chain(args.iter().copied()).collect();
        self.exec_bounded(cwd, &argv, env, limit, max).await
    }

    /// What a git command lists with `-z`, whole.
    pub(crate) async fn run_list(
        &self,
        cwd: &Path,
        args: &[&str],
        limit: Duration,
    ) -> Result<Vec<String>, String> {
        let argv: Vec<&str> = std::iter::once("git").chain(args.iter().copied()).collect();
        let ran = self
            .exec_bounded(cwd, &argv, Vec::new(), limit, MAX_LISTING)
            .await
            .map_err(Unran::into_text)?;
        let what = command_name(&argv);
        if ran.code != Some(0) {
            return Err(failed(&what, &ran));
        }
        let is_whole = ran.stdout.is_empty() || ran.stdout.ends_with('\0');
        if !is_whole || ran.stdout.len() >= MAX_LISTING {
            return Err(format!("{what} lists more than can be looked through"));
        }
        // A name this computer cannot write could not be told apart from another.
        if ran.stdout.contains(char::REPLACEMENT_CHARACTER) {
            return Err(format!("{what} lists a name that cannot be read"));
        }
        Ok(ran
            .stdout
            .split('\0')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect())
    }

    async fn exec(&self, cwd: &Path, argv: &[&str]) -> Result<Ran, String> {
        self.exec_within(cwd, argv, LIMIT)
            .await
            .map_err(Unran::into_text)
    }

    async fn exec_within(&self, cwd: &Path, argv: &[&str], limit: Duration) -> Result<Ran, Unran> {
        self.exec_env_within(cwd, argv, Vec::new(), limit).await
    }

    async fn exec_env_within(
        &self,
        cwd: &Path,
        argv: &[&str],
        env: Vec<(String, String)>,
        limit: Duration,
    ) -> Result<Ran, Unran> {
        self.exec_bounded(cwd, argv, env, limit, MAX_OUTPUT).await
    }

    async fn exec_bounded(
        &self,
        cwd: &Path,
        argv: &[&str],
        env: Vec<(String, String)>,
        limit: Duration,
        max: usize,
    ) -> Result<Ran, Unran> {
        let deadline = tokio::time::Instant::now() + limit;
        let too_slow = || {
            Unran::TooSlow(format!(
                "{} took longer than {}",
                command_name(argv),
                spoken(limit)
            ))
        };
        let program = Program::Shell {
            argv: Some(argv.iter().map(|part| (*part).to_owned()).collect()),
        };
        let opening = self.linux.open(
            self.account,
            program,
            cwd.to_owned(),
            env,
            self.origin.clone(),
            None,
        );
        let mut process = tokio::time::timeout_at(deadline, opening)
            .await
            .map_err(|_| too_slow())?
            .map_err(Unran::Failed)?;
        let _ = process.input.send(SessionInput::Eof).await;
        let Ok(ran) = tokio::time::timeout_at(deadline, read(&mut process.output, max)).await
        else {
            // Killed rather than left to go on: whatever tries again cleans up after it.
            let _ = process.input.try_send(SessionInput::Signal(Signal::Kill));
            return Err(too_slow());
        };
        if ran.code == Some(127) {
            return Err(Unran::Failed(format!(
                "{} is not installed in that account's sandbox yet; open the account once and let its first-time setup finish",
                argv[0]
            )));
        }
        Ok(ran)
    }
}

/// What the program printed, until it exits.
async fn read(output: &mut tokio::sync::mpsc::Receiver<SessionOutput>, max: usize) -> Ran {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let mut code = None;
    while let Some(output) = output.recv().await {
        match output {
            SessionOutput::Stdout(bytes) => keep(&mut stdout, &bytes, max),
            SessionOutput::Stderr(bytes) => keep(&mut stderr, &bytes, MAX_OUTPUT),
            SessionOutput::Clipboard(_) => {}
            SessionOutput::Exit(status) => {
                code = match status {
                    ExitStatus::Code(code) => Some(code),
                    ExitStatus::Signal(_) => None,
                };
                break;
            }
        }
    }
    Ran {
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        code,
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    }
}

/// `git worktree` for `git -c name=value worktree add …`: the program and its command.
fn command_name(argv: &[&str]) -> String {
    let mut words = argv.iter().copied();
    let program = words.next().unwrap_or_default();
    let mut rest = words.peekable();
    while program == "git" && rest.peek() == Some(&"-c") {
        rest.next();
        rest.next();
    }
    match rest.next() {
        Some(command) => format!("{program} {command}"),
        None => program.to_owned(),
    }
}

/// `a minute`, `10 minutes`, `90 seconds`.
fn spoken(limit: Duration) -> String {
    match limit.as_secs() {
        60 => "a minute".to_owned(),
        seconds if seconds >= 60 && seconds % 60 == 0 => format!("{} minutes", seconds / 60),
        seconds => format!("{seconds} seconds"),
    }
}

/// `$1` is the worktree, `$2` the repository. A `.git` that is not a plain file, or that
/// points anywhere but `$2/.git/worktrees/`, is left alone; so is one already relative.
const RELINK: &str = r#"wt=$1 repo=$2
[ -f "$wt/.git" ] && [ ! -L "$wt/.git" ] || exit 0
link=$(sed -n 's/^gitdir: //p' "$wt/.git") || exit 1
case "$link" in "$repo/.git/worktrees/"*) ;; *) exit 0 ;; esac
rest=${link#"$repo/"}
case "$rest" in *..*) exit 0 ;; esac
printf 'gitdir: ../../../%s
' "$rest" > "$wt/.git""#;

/// `<repository>/.claude/worktrees/cm-<name>`, three folders below the repository.
fn is_task_worktree(worktree: &str, repository: &str) -> bool {
    worktree
        .strip_prefix(repository)
        .and_then(|rest| rest.strip_prefix(&format!("/{WORKTREES}/cm-")))
        .is_some_and(|name| !name.is_empty() && !name.contains(['/', '\\']) && !name.contains(".."))
}

fn keep(buffer: &mut Vec<u8>, bytes: &[u8], max: usize) {
    let room = max.saturating_sub(buffer.len());
    buffer.extend_from_slice(&bytes[..bytes.len().min(room)]);
}

/// `git diff --numstat`: added, removed and path per line; `-` for a binary file.
fn files(numstat: &str) -> Vec<TeamChangedFile> {
    numstat
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let (added, removed, path) = (parts.next()?, parts.next()?, parts.next()?);
            let path = super::stream::clean(path, MAX_PATH_CHARS);
            (!path.is_empty()).then(|| TeamChangedFile {
                path,
                added: added.parse().ok(),
                removed: removed.parse().ok(),
            })
        })
        .take(MAX_FILES)
        .collect()
}

/// `git worktree add failed: fatal: …`, the first line of what git said.
pub(crate) fn failed(what: &str, ran: &Ran) -> String {
    let said = super::stream::clean(ran.stderr.lines().next().unwrap_or_default(), 200);
    match ran.code {
        Some(code) if said.is_empty() => format!("{what} failed with exit code {code}"),
        _ if said.is_empty() => format!("{what} failed"),
        _ => format!("{what} failed: {said}"),
    }
}

#[path = "git_aside.rs"]
mod aside;
#[path = "git_registered.rs"]
mod registered;
#[path = "git_submodules.rs"]
mod submodules;
#[path = "git_worktrees.rs"]
mod worktrees;

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
