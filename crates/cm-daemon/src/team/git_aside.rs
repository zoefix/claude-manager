//! Moving a worktree's files aside so that `team.clean` removes it quickly, and putting them
//! back, for `leftovers.rs` and `clean.rs`. Through the shared folder a rename is one request
//! where deleting takes one per file. Every script takes its paths as arguments, never as
//! script text, and starts with a tag line the test Linux knows it by.

use std::path::Path;

use super::Git;

/// Why files set aside are not back in their worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NotBack {
    /// Some could not go back (their names were taken, the worktree was gone): the folder that
    /// held them is now `kept`, which nothing ever deletes.
    Kept,
    /// Nothing ran (Linux stopped, the command failed): they are still set aside, and go back
    /// the next time Linux is asked.
    Unran(String),
}

impl Git<'_> {
    /// Moves what `worktree` holds, but its `.git`, into `aside` (a new folder beside it); both
    /// as Linux sees them. Whether anything moved; what would not move stays where it was.
    pub(crate) async fn set_aside(&self, repository: &Path, worktree: &str, aside: &str) -> bool {
        let argv = ["sh", "-c", SET_ASIDE, "sh", worktree, aside];
        self.exec(repository, &argv)
            .await
            .is_ok_and(|ran| ran.code == Some(0))
    }

    /// What `worktree` holds besides its `.git`, at most 20 names: after its files were set
    /// aside, what would not move or was written since.
    pub(crate) async fn left_in(
        &self,
        repository: &Path,
        worktree: &str,
    ) -> Result<Vec<String>, String> {
        let argv = ["sh", "-c", LEFT_IN, "sh", worktree];
        let ran = self.exec(repository, &argv).await?;
        if ran.code != Some(0) {
            return Err(super::failed("looking in the worktree", &ran));
        }
        Ok(ran
            .stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| super::super::stream::clean(line, 200))
            .collect())
    }

    /// Returns what [`Git::set_aside`] moved into `aside`. Never over a name the worktree has
    /// again: what cannot go back stays, and its folder becomes `kept`.
    pub(crate) async fn put_back(
        &self,
        repository: &Path,
        aside: &str,
        worktree: &str,
        kept: &str,
    ) -> Result<(), NotBack> {
        let argv = ["sh", "-c", PUT_BACK, "sh", aside, worktree, kept];
        match self.exec(repository, &argv).await {
            Ok(ran) if ran.code == Some(0) => Ok(()),
            Ok(ran) if ran.code == Some(1) => Err(NotBack::Kept),
            Ok(ran) => Err(NotBack::Unran(super::failed("putting files back", &ran))),
            Err(problem) => Err(NotBack::Unran(problem)),
        }
    }

    /// Deletes `aside` in a process of its own that outlives this command. A folder set aside
    /// that keeps its name meanwhile is marked as being deleted first, so its files never go
    /// back; unmarked, it is left as it is.
    pub(crate) async fn clear_away(&self, repository: &Path, aside: &str) {
        let argv = ["sh", "-c", CLEAR_AWAY, "sh", aside];
        match self.exec(repository, &argv).await {
            Ok(ran) if ran.code == Some(0) => {}
            Ok(ran) => {
                let problem = super::failed("marking files set aside as deleted", &ran);
                tracing::warn!(%problem, "files set aside were left as they are");
            }
            Err(_) => tracing::warn!("a removed worktree's files were left to delete later"),
        }
    }

    /// Whether every file git has in `worktree` (as Linux sees it) is missing there, and there
    /// are some.
    pub(crate) async fn is_emptied(
        &self,
        repository: &Path,
        worktree: &str,
    ) -> Result<bool, String> {
        let argv = ["sh", "-c", EMPTIED, "sh", worktree];
        let ran = self
            .exec_within(repository, &argv, super::super::worktrees::WORKTREE_LIMIT)
            .await
            .map_err(super::Unran::into_text)?;
        match ran.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(super::failed("looking in the worktree", &ran)),
        }
    }
}

/// `$1` is the worktree, `$2` the new folder. Every name but `.git` moves, hidden ones too;
/// links move as they are. Exits 1 when nothing moved, and leaves no empty folder.
const SET_ASIDE: &str = r#"# cm-aside set
wt=$1 aside=$2
[ -d "$wt" ] && [ ! -L "$wt" ] || exit 1
mkdir -m 700 -- "$aside" || exit 1
moved=0
for f in "$wt"/* "$wt"/.[!.]* "$wt"/..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  [ "${f##*/}" = .git ] && continue
  mv -f -- "$f" "$aside/" && moved=1
done
[ "$moved" = 1 ] && exit 0
rmdir -- "$aside"
exit 1"#;

/// `$1` is the worktree.
const EMPTIED: &str = r#"# cm-aside emptied
cd -- "$1" || exit 2
all=$(git --no-optional-locks ls-files | wc -l) || exit 2
gone=$(git --no-optional-locks ls-files --deleted | wc -l) || exit 2
[ "$all" -gt 0 ] && [ "$gone" -ge "$all" ] && exit 0
exit 1"#;

/// `$1` is the worktree: the names in it but `.git`, at most 20.
const LEFT_IN: &str = r#"# cm-aside left
wt=$1 n=0
for f in "$wt"/* "$wt"/.[!.]* "$wt"/..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  [ "${f##*/}" = .git ] && continue
  printf '%s\n' "${f##*/}"
  n=$((n + 1))
  [ "$n" -ge 20 ] && break
done
exit 0"#;

/// `$1` is the folder set aside, `$2` the worktree, `$3` the name the folder takes when not
/// all of it goes back. A worktree moved whole goes back whole. Exits 0 when everything is back
/// (or nothing was set aside, or it is being deleted), 1 when the folder was kept, 2 when it
/// could not even be kept. An emptied folder that cannot be removed yet holds nothing to keep.
const PUT_BACK: &str = r#"# cm-aside back
aside=$1 wt=$2 kept=$3
[ -d "$aside" ] && [ ! -L "$aside" ] || exit 0
name=${aside##*/}
[ -e "$aside/.cm-task-gone.${name##*.}" ] && exit 0
if [ -f "$aside/.git" ] && [ ! -e "$wt" ] && [ ! -L "$wt" ]; then mv -- "$aside" "$wt" && exit 0; fi
stayed=0
for f in "$aside"/* "$aside"/.[!.]* "$aside"/..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  name=${f##*/}
  if [ -e "$wt/$name" ] || [ -L "$wt/$name" ]; then stayed=1; continue; fi
  mv -- "$f" "$wt/" || stayed=1
done
if [ "$stayed" = 0 ]; then
  rmdir -- "$aside" 2>/dev/null
  exit 0
fi
mv -- "$aside" "$kept" && exit 1
exit 2"#;

/// `$1` is the folder to delete. A folder set aside takes another name first, so that a
/// worktree made again at its place is not given what is left of it; when renaming fails (a
/// program on Windows holds a file in it, GQQ0YZN0), it is tried again, then marked inside
/// (`.cm-task-gone.<random>`, see `PUT_BACK`) instead, and exits 1 when even that fails. The
/// deleting goes on in a process of its own, `setsid` (Linux) keeping it alive once the
/// command's session ends (checked on a real Linux); the mark goes last, and only once nothing
/// else is left.
const CLEAR_AWAY: &str = r#"# cm-aside clear
aside=$1 name=${1##*/} mark=
[ -d "$aside" ] && [ ! -L "$aside" ] || exit 0
case "$name" in .cm-task-aside.*)
  gone=${aside%/*}/.cm-task-gone.${name#.cm-task-aside.}
  mark=.cm-task-gone.${name##*.}
  tries=3
  [ -e "$aside/$mark" ] && tries=1
  while [ ! -e "$gone" ] && [ ! -L "$gone" ]; do
    if mv -- "$aside" "$gone" 2>/dev/null; then
      aside=$gone mark=
      break
    fi
    tries=$((tries - 1))
    [ "$tries" -gt 0 ] || break
    sleep 1
  done
  if [ -n "$mark" ] && [ ! -e "$aside/$mark" ]; then
    true >"$aside/$mark" || exit 1
  fi ;;
esac
delete='aside=$1 mark=$2 name=${1##*/}
cd -P -- "${aside%/*}" || exit 0
n=0
while [ -d "$name" ] && [ ! -L "$name" ]; do
  left=0
  for f in "$name"/* "$name"/.[!.]* "$name"/..?*; do
    [ -e "$f" ] || [ -L "$f" ] || continue
    [ "$f" = "$name/$mark" ] && continue
    rm -rf -- "$f"
    [ -e "$f" ] || [ -L "$f" ] && left=1
  done
  if [ "$left" = 0 ]; then
    [ -z "$mark" ] || rm -f -- "$name/$mark"
    rmdir -- "$name" && exit 0
  fi
  n=$((n + 1))
  [ "$n" -lt 5 ] || exit 1
  sleep 2
done'
if command -v setsid >/dev/null 2>&1; then
  setsid -f sh -c "$delete" sh "$aside" "$mark" </dev/null >/dev/null 2>&1
else
  sh -c "$delete" sh "$aside" "$mark" </dev/null >/dev/null 2>&1 &
fi
exit 0"#;

#[cfg(test)]
#[cfg(unix)]
#[path = "git_aside_tests.rs"]
mod tests;
