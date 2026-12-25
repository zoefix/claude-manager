//! The menu bar extra's phone remote control rows (`docs/daemon-chat/remote.md`, 〈設定 › 手機與
//! 選單列〉): how the relay connection is, a phone asking to pair (with a dot on the icon), and
//! keeping the computer awake. The connection's snapshot leaves `remote.status` out, so it is
//! asked for once per snapshot; `remote.changed` keeps it current after that.

use std::sync::atomic::{AtomicU64, Ordering};

use cm_model::Language;
use cm_proto::method::RemoteStatusGet;
use cm_proto::{
    Event, PairingView, PhoneNoticeKind, RemoteLinkReason, RemoteLinkState, RemoteStatus,
};
use tauri::image::Image;
use tauri::{AppHandle, Manager, Runtime};

use crate::link::{DaemonLink, LinkEvent};

/// What the extra knows about phone remote control.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Remote {
    /// Not asked yet since the last snapshot, or the background service can't say.
    #[default]
    Unknown,
    /// Off: no rows.
    Hidden,
    Shown(RemoteSummary),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemoteSummary {
    pub(crate) state: RemoteLinkState,
    /// Why it is `idle` or `retrying`; older background services say nothing.
    pub(crate) reason: Option<RemoteLinkReason>,
    pub(crate) has_phones: bool,
    pub(crate) online: usize,
    /// The phones with a session open now, in pairing order.
    pub(crate) in_use: Vec<String>,
    /// The phone asking to pair, if one is.
    pub(crate) asking: Option<String>,
    /// A phone this computer did not pair signed in to the member lately.
    pub(crate) has_new_phone: bool,
    pub(crate) is_keeping_awake: bool,
}

fn asking(pairing: Option<&PairingView>) -> Option<String> {
    match pairing {
        Some(PairingView::Requested { name, .. }) => Some(name.as_str().to_owned()),
        _ => None,
    }
}

impl Remote {
    pub(crate) fn of(status: &RemoteStatus) -> Self {
        if !status.is_enabled || status.link.state == RemoteLinkState::Off {
            return Self::Hidden;
        }
        Self::Shown(RemoteSummary {
            state: status.link.state,
            reason: status.link.reason,
            has_phones: !status.phones.is_empty(),
            online: status.phones.iter().filter(|phone| phone.is_online).count(),
            in_use: status
                .phones
                .iter()
                .filter(|phone| phone.is_connected)
                .map(|phone| phone.name.as_str().to_owned())
                .collect(),
            asking: asking(status.pairing.as_ref()),
            has_new_phone: status
                .notices
                .iter()
                .any(|notice| notice.kind == PhoneNoticeKind::NewPhone),
            is_keeping_awake: status.is_keeping_awake,
        })
    }

    /// `remote.pairing` arrives just before the `remote.changed` that carries it too.
    pub(crate) fn follow_pairing(&mut self, pairing: &PairingView) {
        if let Self::Shown(summary) = self {
            summary.asking = asking(Some(pairing));
        }
    }

    pub(crate) fn summary(&self) -> Option<&RemoteSummary> {
        match self {
            Self::Shown(summary) => Some(summary),
            Self::Unknown | Self::Hidden => None,
        }
    }
}

/// The snapshot whose `remote.status` was last asked for, so each is asked for once.
static ASKED_FOR: AtomicU64 = AtomicU64::new(0);

/// Asks for `remote.status` once per snapshot; the answer comes back as a `remote.changed`. A
/// background service without phone remote control refuses, and the rows stay hidden.
pub(crate) fn ask_status_once<R: Runtime>(app: &AppHandle<R>, snapshot: u64) {
    if snapshot == 0 || ASKED_FOR.swap(snapshot, Ordering::Relaxed) == snapshot {
        return;
    }
    let Some(link) = app.try_state::<DaemonLink>() else {
        return;
    };
    let link = link.inner().clone();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        match link.call_typed::<RemoteStatusGet>(()).await {
            Ok(status) => {
                let event = Event::RemoteChanged(Box::new(status));
                crate::native::on_link_event(&handle, LinkEvent::Daemon(&event));
            }
            Err(error) => {
                tracing::debug!(code = %error.code, "no phone remote control status for the menu bar extra");
            }
        }
    });
}

/// Text for the rows, in every interface language; menus use title case in English.
pub(crate) fn status_text(summary: &RemoteSummary, language: Language) -> String {
    let prefix = match language {
        Language::En => "Phone Remote: ",
        Language::ZhTw => "手機遙控：",
        Language::ZhCn => "手机遥控：",
        Language::Ja => "スマートフォン連携：",
    };
    format!("{prefix}{}", state_text(summary, language))
}

fn state_text(summary: &RemoteSummary, language: Language) -> String {
    use Language::{En, Ja, ZhCn, ZhTw};
    let fixed = |en: &str, tw: &str, cn: &str, ja: &str| -> String {
        match language {
            En => en,
            ZhTw => tw,
            ZhCn => cn,
            Ja => ja,
        }
        .to_owned()
    };
    let signed_out = || {
        fixed(
            "Not Signed In",
            "尚未登入會員",
            "尚未登录会员",
            "メンバーシップにサインインしていません",
        )
    };
    let no_phones = || {
        fixed(
            "No Phones Yet",
            "還沒有手機",
            "还没有手机",
            "スマートフォンはまだありません",
        )
    };
    match (summary.state, summary.reason) {
        (RemoteLinkState::Off | RemoteLinkState::Idle, Some(RemoteLinkReason::SignedOut)) => {
            signed_out()
        }
        (RemoteLinkState::Off | RemoteLinkState::Idle, Some(_)) => no_phones(),
        // Without a reason, only a missing sign-in keeps a phone from connecting.
        (RemoteLinkState::Off | RemoteLinkState::Idle, None) if summary.has_phones => signed_out(),
        (RemoteLinkState::Off | RemoteLinkState::Idle, None) => no_phones(),
        (RemoteLinkState::Connecting, _) => {
            fixed("Connecting…", "正在連線⋯", "正在连接…", "接続中…")
        }
        (RemoteLinkState::Connected, _) => connected_text(summary, language),
        (RemoteLinkState::Retrying, reason) => retrying_text(reason, language),
        (RemoteLinkState::Replaced, _) => fixed(
            "Paused, Connected Elsewhere",
            "已在別處連上，已暫停",
            "已在别处连上，已暂停",
            "別の場所で接続したため一時停止中",
        ),
        (RemoteLinkState::KeychainFailed, _) if cfg!(windows) => fixed(
            "Can’t Read Credential Manager",
            "無法讀取認證管理員",
            "无法读取凭据管理器",
            "資格情報マネージャーを読み取れません",
        ),
        (RemoteLinkState::KeychainFailed, _) => fixed(
            "Can’t Read the Keychain",
            "無法讀取鑰匙圈",
            "无法读取钥匙串",
            "キーチェーンを読み取れません",
        ),
    }
}

/// Why it waits, in a few words.
fn retrying_text(reason: Option<RemoteLinkReason>, language: Language) -> String {
    use Language::{En, Ja, ZhCn, ZhTw};
    let (en, tw, cn, ja) = match reason {
        Some(RemoteLinkReason::ServerBusy) => (
            "Server Busy",
            "伺服器忙碌中",
            "服务器繁忙",
            "サーバーが混み合っています",
        ),
        Some(RemoteLinkReason::DeviceLimit) => (
            "Too Many Devices Connected",
            "同時連線的裝置太多",
            "同时连接的设备太多",
            "接続中のデバイスが多すぎます",
        ),
        Some(RemoteLinkReason::Rejected) => (
            "Server Refused the Connection",
            "伺服器不接受連線",
            "服务器拒绝了连接",
            "サーバーが接続を拒否しました",
        ),
        Some(RemoteLinkReason::PhoneRemoteOff) => {
            ("Paused by the Server", "暫停中", "暂停中", "一時停止中")
        }
        _ => (
            "Can’t Reach the Server",
            "連不上伺服器",
            "连不上服务器",
            "サーバーに接続できません",
        ),
    };
    match language {
        En => en,
        ZhTw => tw,
        ZhCn => cn,
        Ja => ja,
    }
    .to_owned()
}

/// A phone in use says which; several say how many; otherwise how many are online.
fn connected_text(summary: &RemoteSummary, language: Language) -> String {
    match (summary.in_use.as_slice(), summary.online, language) {
        ([name], _, Language::En) => format!("“{name}” In Use"),
        ([name], _, Language::ZhTw) => format!("「{name}」使用中"),
        ([name], _, Language::ZhCn) => format!("“{name}”使用中"),
        ([name], _, Language::Ja) => format!("「{name}」を使用中"),
        ([_, _, ..], _, _) => {
            let count = summary.in_use.len();
            match language {
                Language::En => format!("{count} Phones In Use"),
                Language::ZhTw => format!("{count} 支手機使用中"),
                Language::ZhCn => format!("{count} 部手机使用中"),
                Language::Ja => format!("{count} 台を使用中"),
            }
        }
        ([], 0, Language::En) => "Connected".to_owned(),
        ([], 0, Language::ZhTw) => "已連線".to_owned(),
        ([], 0, Language::ZhCn) => "已连接".to_owned(),
        ([], 0, Language::Ja) => "接続済み".to_owned(),
        ([], 1, Language::En) => "Connected · 1 Phone Online".to_owned(),
        ([], count, Language::En) => format!("Connected · {count} Phones Online"),
        ([], count, Language::ZhTw) => format!("已連線 · {count} 支手機在線"),
        ([], count, Language::ZhCn) => format!("已连接 · {count} 部手机在线"),
        ([], count, Language::Ja) => format!("接続済み · {count} 台がオンライン"),
    }
}

/// Takes the status row's place while a phone asks to pair.
pub(crate) fn asking_text(name: &str, language: Language) -> String {
    match language {
        Language::En => format!("“{name}” Wants to Pair"),
        Language::ZhTw => format!("「{name}」要求配對"),
        Language::ZhCn => format!("“{name}”请求配对"),
        Language::Ja => format!("「{name}」がペアリングを求めています"),
    }
}

/// The row under the status while a phone this computer did not pair signed in lately.
pub(crate) fn new_phone_text(language: Language) -> &'static str {
    match language {
        Language::En => "A New Phone Signed In to Your Membership",
        Language::ZhTw => "有新的手機登入了你的會員帳戶",
        Language::ZhCn => "有新的手机登录了你的会员账户",
        Language::Ja => "新しいスマートフォンがメンバーシップにサインインしました",
    }
}

pub(crate) fn awake_text(language: Language) -> &'static str {
    match language {
        Language::En => "A Conversation Is Working, Staying Awake",
        Language::ZhTw => "對話進行中，暫不睡眠",
        Language::ZhCn => "对话进行中，暂不睡眠",
        Language::Ja => "会話が進行中のためスリープしません",
    }
}

/// Added to the tooltip while a phone is in use.
pub(crate) fn in_use_text(language: Language) -> &'static str {
    match language {
        Language::En => "phone in use",
        Language::ZhTw => "手機使用中",
        Language::ZhCn => "手机使用中",
        Language::Ja => "スマートフォンを使用中",
    }
}

/// The icon with a dot at its top right, cut out of the glyph so it reads at menu bar size.
pub(crate) fn with_dot(icon: &Image<'_>) -> Image<'static> {
    let (width, height) = (icon.width(), icon.height());
    let size = width.min(height) as f32;
    let (center_x, center_y) = (width as f32 - size * 0.14, size * 0.16);
    let dot = size * 0.13;
    let gap = dot + size * 0.06;
    let mut rgba = icon.rgba().to_vec();
    for (index, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (index as u32 % width) as f32 + 0.5;
        let y = (index as u32 / width) as f32 + 0.5;
        let distance = ((x - center_x).powi(2) + (y - center_y).powi(2)).sqrt();
        let fill = (dot + 0.5 - distance).clamp(0.0, 1.0);
        let keep = (distance - gap + 0.5).clamp(0.0, 1.0);
        let glyph = f32::from(pixel[3]) * keep;
        // A template icon only uses alpha; elsewhere the dot takes the glyph's black.
        let alpha = fill * 255.0 + (1.0 - fill) * glyph;
        if fill > 0.0 {
            pixel[..3].copy_from_slice(&[0, 0, 0]);
        }
        pixel[3] = alpha.round().clamp(0.0, 255.0) as u8;
    }
    Image::new_owned(rgba, width, height)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn status(state: &str, phones: serde_json::Value, pairing: serde_json::Value) -> RemoteStatus {
        let mut value = json!({
            "isEnabled": state != "off",
            "link": {"state": state, "since": "2026-11-21T10:00:00Z"},
            "phones": phones,
            "isKeepingAwake": false,
            "phoneLimit": 5,
        });
        if !pairing.is_null() {
            value["pairing"] = pairing;
        }
        serde_json::from_value(value).unwrap()
    }

    fn phone(name: &str, is_online: bool, is_connected: bool) -> serde_json::Value {
        json!({
            "id": name, "name": name, "platform": "ios", "appVersion": "1.0.3",
            "pairedAt": "2026-11-20T09:00:00Z", "lastSeenAt": "2026-11-21T08:30:00Z",
            "isOnline": is_online, "isConnected": is_connected, "isSignedOut": false,
            "canSend": true, "canAnswer": true, "canUseFullAccess": false
        })
    }

    fn text(remote: &Remote, language: Language) -> String {
        status_text(remote.summary().unwrap(), language)
    }

    #[test]
    fn hides_the_rows_while_phone_remote_control_is_off() {
        assert_eq!(
            Remote::of(&status("off", json!([]), json!(null))),
            Remote::Hidden
        );
    }

    #[test]
    fn names_the_phone_in_use_or_counts_them() {
        let one = Remote::of(&status(
            "connected",
            json!([
                phone("Zoe 的 iPhone", true, true),
                phone("Pixel", false, false)
            ]),
            json!(null),
        ));
        assert_eq!(
            text(&one, Language::ZhTw),
            "手機遙控：「Zoe 的 iPhone」使用中"
        );
        assert_eq!(
            text(&one, Language::En),
            "Phone Remote: “Zoe 的 iPhone” In Use"
        );

        let two = Remote::of(&status(
            "connected",
            json!([phone("A", true, true), phone("B", true, true)]),
            json!(null),
        ));
        assert_eq!(text(&two, Language::ZhTw), "手機遙控：2 支手機使用中");

        let online = Remote::of(&status(
            "connected",
            json!([phone("A", true, false), phone("B", false, false)]),
            json!(null),
        ));
        assert_eq!(
            text(&online, Language::ZhTw),
            "手機遙控：已連線 · 1 支手機在線"
        );
        assert_eq!(
            text(&online, Language::En),
            "Phone Remote: Connected · 1 Phone Online"
        );
    }

    #[test]
    fn says_every_other_state_in_every_language() {
        let states = [
            "idle",
            "connecting",
            "retrying",
            "replaced",
            "keychainFailed",
        ];
        for state in states {
            for phones in [json!([]), json!([phone("A", false, false)])] {
                let remote = Remote::of(&status(state, phones, json!(null)));
                let english = text(&remote, Language::En);
                for &language in Language::ALL {
                    let translated = text(&remote, language);
                    assert!(translated.len() > 12, "{state} in {language}: {translated}");
                    if language != Language::En {
                        assert_ne!(
                            translated, english,
                            "{state} is not translated into {language}"
                        );
                    }
                }
            }
        }
        let idle = Remote::of(&status("idle", json!([]), json!(null)));
        assert_eq!(text(&idle, Language::ZhTw), "手機遙控：還沒有手機");
        let signed_out = Remote::of(&status(
            "idle",
            json!([phone("A", false, false)]),
            json!(null),
        ));
        assert_eq!(text(&signed_out, Language::ZhTw), "手機遙控：尚未登入會員");
    }

    fn with(state: &str, reason: &str, notices: serde_json::Value) -> Remote {
        let mut value = serde_json::to_value(status(state, json!([]), json!(null))).unwrap();
        value["link"]["reason"] = json!(reason);
        value["notices"] = notices;
        Remote::of(&serde_json::from_value(value).unwrap())
    }

    #[test]
    fn says_why_it_is_idle_or_retrying() {
        let cases = [
            ("idle", "signedOut", "手機遙控：尚未登入會員"),
            ("idle", "noPhones", "手機遙控：還沒有手機"),
            ("retrying", "unreachable", "手機遙控：連不上伺服器"),
            ("retrying", "serverBusy", "手機遙控：伺服器忙碌中"),
            ("retrying", "deviceLimit", "手機遙控：同時連線的裝置太多"),
            ("retrying", "rejected", "手機遙控：伺服器不接受連線"),
            ("retrying", "phoneRemoteOff", "手機遙控：暫停中"),
        ];
        for (state, reason, expected) in cases {
            let remote = with(state, reason, json!([]));
            assert_eq!(text(&remote, Language::ZhTw), expected, "{state}/{reason}");
            for &language in Language::ALL {
                if language != Language::ZhTw {
                    assert_ne!(text(&remote, language), expected, "{reason} in {language}");
                }
            }
        }
    }

    #[test]
    fn notes_a_new_phone_but_not_a_failed_sign_out() {
        let notice =
            |kind: &str| json!([{"device": "d1", "kind": kind, "at": "2026-11-21T10:00:00Z"}]);
        let new = with("connected", "noPhones", notice("newPhone"));
        assert!(new.summary().unwrap().has_new_phone);
        let failed = with("connected", "noPhones", notice("signOutFailed"));
        assert!(!failed.summary().unwrap().has_new_phone);
        assert_eq!(
            new_phone_text(Language::ZhTw),
            "有新的手機登入了你的會員帳戶"
        );
        for &language in Language::ALL {
            assert!(!new_phone_text(language).is_empty());
        }
    }

    #[test]
    fn follows_a_phone_asking_to_pair() {
        let requested = json!({
            "state": "requested", "name": "Zoe 的 Pixel", "platform": "android",
            "appVersion": "1.0.3", "check": "482913", "expiresAt": "2026-11-21T10:02:00Z"
        });
        let mut remote = Remote::of(&status("connected", json!([]), requested.clone()));
        assert_eq!(
            remote.summary().unwrap().asking.as_deref(),
            Some("Zoe 的 Pixel")
        );
        assert_eq!(
            asking_text("Zoe 的 Pixel", Language::ZhTw),
            "「Zoe 的 Pixel」要求配對"
        );

        remote.follow_pairing(&PairingView::Expired);
        assert_eq!(remote.summary().unwrap().asking, None);
        remote.follow_pairing(&serde_json::from_value(requested).unwrap());
        assert!(remote.summary().unwrap().asking.is_some());
    }

    #[test]
    fn cuts_a_dot_into_the_top_right_of_the_icon() {
        let size = 44;
        let full = Image::new_owned(vec![0; size * size * 4], size as u32, size as u32);
        let mut solid = full.rgba().to_vec();
        for pixel in solid.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        let icon = Image::new_owned(solid, size as u32, size as u32);
        let dotted = with_dot(&icon);
        let alpha = |x: usize, y: usize| dotted.rgba()[(y * size + x) * 4 + 3];
        assert_eq!(alpha(38, 7), 255, "the dot");
        assert_eq!(alpha(38, 13), 0, "the gap around it");
        assert_eq!(alpha(10, 30), 255, "the rest of the glyph");
        let blank = with_dot(&full);
        assert_eq!(blank.rgba()[(7 * size + 38) * 4 + 3], 255);
        assert_eq!(blank.rgba()[(30 * size + 10) * 4 + 3], 0);
    }
}
