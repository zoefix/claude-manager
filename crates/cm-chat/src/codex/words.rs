//! What the engine says in words of its own, for a viewer that does not know a notice's code.

pub(crate) fn retrying(is_half_said: bool, official: &str) -> String {
    let what = if is_half_said {
        "连线断了，上面那条没说完，Codex 正在重试"
    } else {
        "连线断了，Codex 正在重试"
    };
    if official.is_empty() {
        what.to_owned()
    } else {
        format!("{what}（{official}）")
    }
}

pub(crate) fn recovered(is_half_said: bool) -> String {
    let what = if is_half_said {
        "连线断过，上面那条没说完，后面重说了一次"
    } else {
        "连线断过，已经接上"
    };
    what.to_owned()
}

/// What a yes to a plan says.
pub(crate) fn go_ahead() -> String {
    "照这份计划做".to_owned()
}

pub(crate) fn compacted() -> String {
    "对话已经压缩，Codex 会接着做".to_owned()
}

/// A warning of the server's.
pub(crate) fn warned(official: &str) -> String {
    format!("Codex 提醒：“{official}”")
}

pub(crate) fn half_said() -> String {
    "上面那条没说完".to_owned()
}
