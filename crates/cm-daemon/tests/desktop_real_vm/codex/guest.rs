//! What there is and what goes on in the account's Linux, asked with plain commands.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cm_client::ConnectOptions;
use cm_proto::ExitStatus;

use crate::linux;

const LIMIT: Duration = Duration::from_secs(60);

/// Each line is `name=value`; sizes are in KiB, but for what systemd counts.
const FACTS: &str = r#"printf 'state=%s\n' "$(systemctl is-active cm-codex.service 2>/dev/null)"
systemctl show cm-codex.service -p MainPID -p MemoryCurrent -p MemoryPeak -p NRestarts 2>/dev/null
printf 'version=%s\n' "$(/usr/local/bin/codex --version 2>/dev/null)"
printf 'programs=%s\n' "$(du -sk /usr/local/lib/cm/codex 2>/dev/null | cut -f1)"
printf 'records=%s\n' "$(du -sk ~/.codex 2>/dev/null | cut -f1)"
printf 'disk_used=%s\n' "$(df -k --output=used / | tail -n 1 | tr -d ' ')"
awk '/^(MemTotal|MemAvailable):/ { sub(":", "", $1); print $1 "=" $2 }' /proc/meminfo"#;

/// The relays that run, each with its folder: a conversation's runs in the conversation's folder.
/// The pattern is put together, so that the script never finds itself.
const RELAYS: &str = r#"word='"rel'; word="${word}ay"
for process in /proc/[0-9]*; do
  line=$(tr '\0' ' ' 2>/dev/null <"$process/cmdline") || continue
  case "$line" in *python3*exec*"$word"*) ;; *) continue ;; esac
  printf '%s %s\n' "${process#/proc/}" "$(readlink "$process/cwd" 2>/dev/null)"
done"#;

/// How many of each program Codex's service runs, and the memory they take together.
const TAKERS: &str = r#"group=$(systemctl show cm-codex.service -p ControlGroup --value)
find "/sys/fs/cgroup$group" -name cgroup.procs -exec cat {} + | while read -r process; do
  name=$(tr ' ' _ 2>/dev/null <"/proc/$process/comm") || continue
  size=$(sudo -n awk '/^Pss:/ { print $2 }' "/proc/$process/smaps_rollup" 2>/dev/null)
  echo "$name ${size:-0}"
done | awk '{ count[$1]++; size[$1] += $2 }
  END { for (name in count) printf "%d %s take %d MiB\n", count[name], name, size[name] / 1024 }'"#;

pub struct Guest {
    options: ConnectOptions,
    account: String,
    pub folder: PathBuf,
}

impl Guest {
    pub fn new(options: ConnectOptions, account: String, folder: PathBuf) -> Self {
        Self {
            options,
            account,
            folder,
        }
    }

    /// What `script` says, or how it failed.
    pub async fn sh(&self, script: &str) -> Result<String, String> {
        self.sh_within(script, LIMIT).await
    }

    pub async fn sh_within(&self, script: &str, limit: Duration) -> Result<String, String> {
        let ran = linux::sh_in(&self.options, &self.account, &self.folder, script, limit).await;
        match ran.status {
            Some(ExitStatus::Code(0)) => Ok(ran.output),
            status => Err(format!("a command in Linux: {status:?} {}", ran.output)),
        }
    }

    pub async fn facts(&self) -> Result<Facts, String> {
        let said = self.sh(FACTS).await?;
        let pairs = said.lines().filter_map(|line| line.split_once('='));
        Ok(Facts(
            pairs
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
        ))
    }

    /// What each program of Codex's service takes.
    pub async fn takers(&self) -> Result<String, String> {
        Ok(self.sh(TAKERS).await?.replace('\n', ", "))
    }

    /// The processes that link this folder's conversations to Codex's server.
    pub async fn relays(&self) -> Result<Vec<u32>, String> {
        let folder = self.folder.to_string_lossy().into_owned();
        let said = self.sh(RELAYS).await?;
        let relays = said.lines().filter_map(|line| line.split_once(' '));
        let ours = relays.filter(|(_, place)| *place == folder);
        Ok(ours.filter_map(|(id, _)| id.parse().ok()).collect())
    }

    /// Asks `every` so often until `script` says `wanted`; how long that took.
    pub async fn until_says(
        &self,
        script: &str,
        wanted: &str,
        every: Duration,
        limit: Duration,
    ) -> Result<Duration, String> {
        let began = Instant::now();
        loop {
            // One that fails may still say what is wanted, as `systemctl is-active` does.
            let said = self.sh(&format!("{script} || true")).await?;
            if said == wanted {
                return Ok(began.elapsed());
            }
            if began.elapsed() >= limit {
                return Err(format!(
                    "`{script}` says {said:?} after {} s, not {wanted:?}",
                    limit.as_secs()
                ));
            }
            tokio::time::sleep(every).await;
        }
    }
}

pub struct Facts(BTreeMap<String, String>);

impl Facts {
    pub fn get(&self, name: &str) -> &str {
        self.0.get(name).map_or("", String::as_str)
    }

    pub fn number(&self, name: &str) -> u64 {
        self.get(name).parse().unwrap_or(0)
    }

    pub fn is_serving(&self) -> bool {
        self.get("state") == "active"
    }

    /// In MiB: what Codex's service takes, and what is left of Linux's memory.
    pub fn memory(&self) -> String {
        format!(
            "service {} MiB now, {} MiB at most; Linux has {} of {} MiB left",
            self.number("MemoryCurrent") / (1 << 20),
            self.number("MemoryPeak") / (1 << 20),
            self.number("MemAvailable") / 1024,
            self.number("MemTotal") / 1024,
        )
    }

    pub fn disk(&self) -> String {
        format!(
            "programs {} MiB, ~/.codex {} MiB, the whole Linux {} MiB",
            self.number("programs") / 1024,
            self.number("records") / 1024,
            self.number("disk_used") / 1024,
        )
    }
}
