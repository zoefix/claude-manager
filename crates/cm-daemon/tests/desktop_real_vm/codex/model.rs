//! The offline model (`model.py`) in the account's Linux: a service of its own there, which the
//! person's `~/.codex/config.toml` names in place of OpenAI's, and Claude Code's settings in place
//! of Anthropic's once its sign-in is made up (`made_up.py`).

use std::time::{Duration, Instant};

use cm_proto::{ClaudeEngineStanding, CodexSignIn, method};
use serde::Deserialize;
use serde_json::Value;

use super::account::{Account, target};
use super::guest::Guest;

const SIGN_IN_LIMIT: Duration = Duration::from_secs(90);
const SOON: Duration = Duration::from_secs(1);

/// What it consists of.
pub const FILES: [&str; 4] = ["model.py", "lines.py", "claude_wire.py", "config.toml"];

/// Brings its files itself: the folder it runs in may be a person's own, and gets nothing.
const INSTALL: &str = concat!(
    r#"set -eu
place=/opt/offline-model
sudo -n install -d -o "$(id -un)" "$place"
cat >"$place/model.py" <<'END_OF_MODEL'
"#,
    include_str!("model.py"),
    r#"END_OF_MODEL
cat >"$place/lines.py" <<'END_OF_LINES'
"#,
    include_str!("lines.py"),
    r#"END_OF_LINES
cat >"$place/claude_wire.py" <<'END_OF_WIRE'
"#,
    include_str!("claude_wire.py"),
    r#"END_OF_WIRE
mkdir -p ~/.codex
cat >~/.codex/config.toml <<'END_OF_SETTINGS'
"#,
    include_str!("config.toml"),
    r#"END_OF_SETTINGS
: >"$place/asked.jsonl"
sudo -n tee /etc/systemd/system/offline-model.service >/dev/null <<UNIT
[Unit]
Description=A model that is offline
[Service]
User=$(id -un)
ExecStart=/usr/bin/python3 -I $place/model.py $place
Restart=always
[Install]
WantedBy=multi-user.target
UNIT
sudo -n systemctl daemon-reload
sudo -n systemctl enable offline-model.service 2>/dev/null
sudo -n systemctl restart offline-model.service
for _ in $(seq 50); do
  python3 -I -c 'import urllib.request as r; r.urlopen("http://127.0.0.1:8123/models")' 2>/dev/null && exit 0
  sleep 0.2
done
systemctl status --no-pager offline-model.service
exit 1"#
);

/// Codex's server reads who is signed in as it starts.
const MAKE_UP: &str = concat!(
    r#"set -eu
python3 -I - "$PWD" "$claude" <<'END_OF_SIGN_INS'
"#,
    include_str!("made_up.py"),
    r#"END_OF_SIGN_INS
sudo -n systemctl stop cm-codex.service"#
);

/// What the folder a walk works in is to the account's Claude Code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claude {
    /// It was never there.
    New,
    /// It was told to trust it.
    Trusted,
    /// The account has none.
    Missing,
}

/// One request the model got.
#[derive(Debug, Deserialize)]
pub struct Asked {
    /// The person's last sentence in it.
    pub said: String,
    /// What the tools gave back since.
    pub step: u32,
    /// How long the whole conversation in it is.
    pub rows: u32,
    /// What the conversation has to work with; told with the first request of a sentence.
    #[serde(default)]
    pub tools: Vec<String>,
}

/// Until it answers.
pub async fn install(guest: &Guest) -> Result<(), String> {
    guest.sh(INSTALL).await.map(|_| ())
}

/// It goes away, or comes back: `stop` or `start`.
pub async fn has_it(guest: &Guest, what: &str) -> Result<(), String> {
    let order = format!("sudo -n systemctl {what} offline-model.service");
    guest.sh(&order).await.map(|_| ())
}

/// Gives it lines to say (`lines.py`) in place of those it had.
pub async fn learn(guest: &Guest, lines: &[Value]) -> Result<(), String> {
    let lines = serde_json::to_string(lines).unwrap();
    let write = format!("cat >/opt/offline-model/lines.json <<'END'\n{lines}\nEND");
    guest.sh(&write).await.map(|_| ())
}

/// Has the account count as signed in to Codex, and to Claude Code where it has that, by keys that
/// are made up. `claude`: what the folder `guest` works in is to it.
pub async fn make_up_sign_ins(
    account: &Account,
    guest: &Guest,
    claude: Claude,
) -> Result<(), String> {
    let word = match claude {
        Claude::New => "new",
        Claude::Trusted => "trusted",
        Claude::Missing => "missing",
    };
    guest.sh(&format!("claude={word}\n{MAKE_UP}")).await?;
    let began = Instant::now();
    loop {
        let engines = account
            .window
            .call::<method::EngineRefresh>(target(account.id));
        let codex = account
            .window
            .call::<method::CodexRefresh>(target(account.id));
        let (engines, codex) = tokio::join!(engines, codex);
        let has_claude = claude == Claude::Missing
            || engines
                .as_ref()
                .is_ok_and(|engines| engines.cli.state == ClaudeEngineStanding::Ready);
        let has_codex = codex
            .as_ref()
            .is_ok_and(|codex| matches!(codex.sign_in, CodexSignIn::SignedIn { .. }));
        if has_claude && has_codex {
            return Ok(());
        }
        if began.elapsed() > SIGN_IN_LIMIT {
            return Err(format!("nobody is signed in: {engines:?}, {codex:?}"));
        }
        tokio::time::sleep(SOON).await;
    }
}

pub async fn asked(guest: &Guest) -> Result<Vec<Asked>, String> {
    let noted = guest
        .sh("cat /opt/offline-model/asked.jsonl 2>/dev/null || true")
        .await?;
    let requests = noted.lines().map(serde_json::from_str);
    requests
        .collect::<Result<_, _>>()
        .map_err(|error| format!("the model's notes: {error}"))
}

/// How often the model was asked to begin an answer to exactly `said`.
pub async fn times_asked(guest: &Guest, said: &str) -> Result<usize, String> {
    let asked = asked(guest).await?;
    let begun = asked.iter().filter(|asked| asked.step == 0);
    Ok(begun.filter(|asked| asked.said == said).count())
}
