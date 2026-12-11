//! The host side: pages attaching again, the person's input, the native windows.

use std::time::Duration;

use cm_desktop_wire::{Role, WindowAction};
use serde_json::json;

use super::{Linux, frame, state, window};
use crate::desktop::engine::*;

#[tokio::test(start_paused = true)]
async fn has_linux_draw_everything_again_for_a_page_that_reloaded() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.attach(1);
    linux
        .engine
        .native_state(1, state(800, 600), Instant::now());
    linux.effects();
    let (message, payload) = frame(1, 1);
    linux.send_with(&message, &payload).unwrap();
    linux.effects();
    linux.engine.detach(1);
    let messages = linux.attach(1);
    let to_linux: Vec<&ToGuest> = messages
        .iter()
        .filter_map(|effect| match effect {
            Effect::Guest(message) => Some(message),
            _ => None,
        })
        .collect();
    assert!(matches!(
        to_linux[0],
        ToGuest::Configure {
            id: 1,
            width: 800,
            ..
        }
    ));
    assert_eq!(to_linux[1], &ToGuest::FrameDone { id: 1, serial: 1 });
    assert!(
        !messages
            .iter()
            .any(|effect| matches!(effect, Effect::Frame(..)))
    );
}

#[tokio::test(start_paused = true)]
async fn takes_input_only_for_the_windows_own_surfaces() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.open(5);
    linux.send(&window(6, Role::Popup, Some(1), 0, 0)).unwrap();
    let motion = |id| json!([{"type": "pointer_motion", "id": id, "x": 1.0, "y": 2.0}]);
    assert!(linux.input(1, motion(5)).is_err());
    assert!(linux.input(1, motion(99)).is_err());
    assert!(linux.guest().is_empty(), "nothing of a refused batch");
    linux.input(1, motion(6)).unwrap();
    assert_eq!(
        linux.guest(),
        [ToGuest::PointerMotion {
            id: 6,
            x: 1.0,
            y: 2.0
        }]
    );
    assert!(linux.input(42, json!([])).is_err(), "no such window");
}

#[tokio::test(start_paused = true)]
async fn copies_and_opens_links_only_right_after_the_persons_input() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.engine.focus(1, true);
    linux.effects();
    let copy = ToHost::Clipboard {
        text: "secret".to_owned(),
    };
    linux.send(&copy).unwrap();
    assert!(linux.effects().is_empty());
    linux
        .input(
            1,
            json!([{"type": "pointer_motion", "id": 1, "x": 0.0, "y": 0.0}]),
        )
        .unwrap();
    linux.effects();
    linux.send(&copy).unwrap();
    assert!(
        linux.effects().is_empty(),
        "moving the pointer is not asking"
    );
    linux
        .input(1, json!([{"type": "key", "code": 46, "pressed": true}]))
        .unwrap();
    linux.effects();
    linux.send(&copy).unwrap();
    assert_eq!(linux.effects(), [Effect::Clipboard("secret".to_owned())]);
    for refused in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "claude://login",
        "not a url",
    ] {
        linux
            .send(&ToHost::OpenUrl {
                url: refused.to_owned(),
            })
            .unwrap();
        assert!(linux.effects().is_empty(), "{refused}");
    }
    linux
        .send(&ToHost::OpenUrl {
            url: "https://claude.ai/settings".to_owned(),
        })
        .unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::OpenUrl("https://claude.ai/settings".to_owned())]
    );
    tokio::time::advance(Duration::from_secs(11)).await;
    linux.send(&copy).unwrap();
    linux
        .send(&ToHost::OpenUrl {
            url: "https://claude.ai/".to_owned(),
        })
        .unwrap();
    assert!(linux.effects().is_empty(), "too long after the input");
}

/// Calls `focus` by hand, as `Session::create_window` does for a window that has the focus as
/// it is made: before the window's first configure.
#[tokio::test(start_paused = true)]
async fn a_window_with_the_focus_as_it_is_made_has_it_in_linux() {
    let mut linux = Linux::new();
    linux.engine.opened(Instant::now());
    linux.send(&window(1, Role::Toplevel, None, 0, 0)).unwrap();
    assert!(matches!(
        linux.effects()[..],
        [
            Effect::Native(1, Native::Create { focus: true, .. }),
            Effect::Running
        ]
    ));
    linux.engine.focus(1, true);
    // As `Session::read_state` builds it: activated while the engine has the window focused.
    let made = NativeState {
        activated: linux.engine.focused() == Some(1),
        ..state(800, 600)
    };
    linux.engine.native_state(1, made, Instant::now());
    assert_eq!(
        linux.guest(),
        [
            ToGuest::KeyboardFocus { id: Some(1) },
            ToGuest::Configure {
                id: 1,
                width: 800,
                height: 600,
                activated: true,
                maximized: false,
                fullscreen: false
            }
        ]
    );
    linux
        .input(1, json!([{"type": "key", "code": 46, "pressed": true}]))
        .unwrap();
    linux.effects();
    linux
        .send(&ToHost::Clipboard {
            text: "copied".to_owned(),
        })
        .unwrap();
    assert_eq!(linux.effects(), [Effect::Clipboard("copied".to_owned())]);
}

#[tokio::test(start_paused = true)]
async fn a_window_made_in_front_keeps_the_focus_the_one_behind_lost() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.engine.focus(1, true);
    linux.effects();
    linux.send(&window(2, Role::Toplevel, None, 0, 0)).unwrap();
    assert!(matches!(
        linux.effects()[..],
        [Effect::Native(2, Native::Create { focus: true, .. })]
    ));
    linux.engine.focus(2, true);
    linux.engine.focus(1, false);
    assert_eq!(linux.guest(), [ToGuest::KeyboardFocus { id: Some(2) }]);
    assert_eq!(linux.engine.focused(), Some(2));
}

#[tokio::test(start_paused = true)]
async fn pastes_with_the_held_ctrl_and_lets_go_of_keys_with_the_focus() {
    let text = || {
        vec![cm_desktop_wire::ClipboardItem {
            mime: "text/plain;charset=utf-8".to_owned(),
            len: 2,
        }]
    };
    let mut linux = Linux::new();
    linux.open(1);
    linux.engine.focus(1, true);
    assert_eq!(linux.guest(), [ToGuest::KeyboardFocus { id: Some(1) }]);
    linux
        .engine
        .paste(1, text(), b"hi", Vec::new(), Instant::now())
        .unwrap();
    let pasted = linux.effects();
    let offer = cm_desktop_wire::encode(
        &ToGuest::ClipboardOffer {
            items: text(),
            files: Vec::new(),
        },
        b"hi",
    )
    .unwrap();
    assert_eq!(pasted[0], Effect::Encoded(offer), "the offer first");
    assert_eq!(pasted.len(), 5, "Ctrl, V, V, Ctrl");
    linux
        .input(1, json!([{"type": "key", "code": 29, "pressed": true}]))
        .unwrap();
    linux.effects();
    linux
        .engine
        .paste(1, text(), b"hi", Vec::new(), Instant::now())
        .unwrap();
    assert_eq!(
        linux.effects().len(),
        3,
        "only V while the person holds Ctrl"
    );
    assert!(
        linux
            .engine
            .paste(1, text(), b"too long", Vec::new(), Instant::now())
            .is_err(),
        "an offer that does not match its bytes"
    );
    assert!(linux.effects().is_empty(), "and no keystroke");
    linux.engine.focus(1, false);
    assert_eq!(
        linux.guest(),
        [
            ToGuest::Key {
                code: 29,
                pressed: false
            },
            ToGuest::KeyboardFocus { id: None }
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn drags_the_window_only_while_the_person_presses_in_it() {
    let mut linux = Linux::new();
    linux.open(1);
    let drag = ToHost::Request {
        id: 1,
        action: WindowAction::Move,
    };
    linux.send(&drag).unwrap();
    assert!(linux.effects().is_empty());
    linux
        .input(
            1,
            json!([{"type": "pointer_button", "id": 1, "button": 272, "pressed": true}]),
        )
        .unwrap();
    linux.effects();
    linux.send(&drag).unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::Native(1, Native::Act(WindowAction::Move))]
    );
    linux.send(&drag).unwrap();
    assert!(linux.effects().is_empty(), "the drag took the press");
    linux
        .send(&ToHost::Request {
            id: 1,
            action: WindowAction::Maximize,
        })
        .unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::Native(1, Native::Act(WindowAction::Maximize))]
    );
}

#[tokio::test(start_paused = true)]
async fn follows_linux_resizing_its_window_but_not_it_catching_up() {
    let resized = |width, height| ToHost::Window {
        id: 1,
        role: Role::Toplevel,
        parent: None,
        x: 0,
        y: 0,
        width,
        height,
    };
    let mut linux = Linux::new();
    linux.open(1);
    linux
        .engine
        .native_state(1, state(800, 600), Instant::now());
    linux
        .engine
        .native_state(1, state(900, 700), Instant::now());
    assert!(matches!(
        linux.guest()[..],
        [
            ToGuest::Configure { width: 800, .. },
            ToGuest::Configure {
                width: 900,
                height: 700,
                ..
            }
        ]
    ));
    linux
        .engine
        .native_state(1, state(900, 700), Instant::now());
    assert!(linux.guest().is_empty(), "the same configure once");
    linux.send(&resized(800, 600)).unwrap();
    assert!(
        linux.effects().is_empty(),
        "an older size while it catches up"
    );
    linux.send(&resized(900, 700)).unwrap();
    assert!(linux.effects().is_empty(), "already that size");
    linux.send(&resized(1000, 750)).unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::Native(
            1,
            Native::Resize {
                width: 1000,
                height: 750
            }
        )],
        "a size of its own, however soon"
    );
    tokio::time::advance(CATCH_UP * 2).await;
    linux.send(&resized(800, 600)).unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::Native(
            1,
            Native::Resize {
                width: 800,
                height: 600
            }
        )],
        "an old size long after is a resize of its own"
    );
}

#[tokio::test(start_paused = true)]
async fn drops_the_strip_in_full_screen_and_gives_linux_the_whole_height() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.attach(1);
    linux
        .engine
        .native_state(1, state(1000, 700), Instant::now());
    assert!(
        linux
            .effects()
            .contains(&Effect::Page(1, PageMessage::Inset { top_inset: 28 }))
    );
    let fullscreen = NativeState {
        height: 728,
        fullscreen: true,
        top_inset: 0,
        ..state(1000, 700)
    };
    linux.engine.native_state(1, fullscreen, Instant::now());
    let effects = linux.effects();
    assert_eq!(
        effects,
        [
            Effect::Page(1, PageMessage::Inset { top_inset: 0 }),
            Effect::Guest(ToGuest::Configure {
                id: 1,
                width: 1000,
                height: 728,
                activated: true,
                maximized: false,
                fullscreen: true
            })
        ]
    );
    assert_eq!(
        serde_json::to_value(PageMessage::Inset { top_inset: 0 }).unwrap(),
        json!({"type": "inset", "topInset": 0})
    );
    // A page that loads again learns the strip as it is now.
    linux.engine.detach(1);
    assert!(
        linux
            .attach(1)
            .contains(&Effect::Page(1, PageMessage::Inset { top_inset: 0 }))
    );
    linux
        .engine
        .native_state(1, state(1000, 700), Instant::now());
    assert!(
        linux
            .effects()
            .contains(&Effect::Page(1, PageMessage::Inset { top_inset: 28 }))
    );
}

#[test]
fn linux_hears_each_switch_of_light_and_dark_once() {
    let mut early = Engine::new();
    early.appearance(true);
    assert!(early.take_effects().is_empty(), "nothing before hello");

    let mut linux = Linux::new();
    linux.engine.appearance(false);
    assert!(linux.guest().is_empty(), "hello already said light");
    linux.engine.appearance(true);
    linux.engine.appearance(true);
    assert_eq!(linux.guest(), [ToGuest::Appearance { dark: true }]);
    linux.engine.appearance(false);
    assert_eq!(linux.guest(), [ToGuest::Appearance { dark: false }]);
}
