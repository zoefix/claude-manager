//! macOS: copying the pasteboard to put it back, writing the result for this Mac only and
//! marked transient and concealed, and putting the copy back.
//!
//! Some data is made only when read (an app's promise, another device's Universal Clipboard),
//! which can take long. Another device's clipboard is not read at all, the copy stops after
//! [`SAVE_BUDGET`], and anything not copied whole is not put back. A password manager's
//! concealed copy is never put back either: it clears its own copy later by the change count,
//! which putting it back would defeat.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSPasteboard, NSPasteboardContentsOptions, NSPasteboardItem, NSPasteboardTypeString,
    NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSString};

/// nspasteboard.org's markers: clipboard managers neither keep nor show the text.
const TRANSIENT: &str = "org.nspasteboard.TransientType";
const CONCEALED: &str = "org.nspasteboard.ConcealedType";
/// What came from another device through Universal Clipboard and is fetched when read.
const REMOTE: &str = "com.apple.is-remote-clipboard";
const MAX_SAVED_BYTES: usize = 64 << 20;
const SAVE_BUDGET: Duration = Duration::from_millis(1_500);

/// Every item's data of every type.
pub(super) type Saved = Vec<Vec<(Retained<NSString>, Retained<NSData>)>>;

/// The pasteboard to put back after the paste; `None` when it must not or could not be
/// copied whole.
pub(super) fn save(pasteboard: &NSPasteboard, abandoned: &AtomicBool) -> Option<Saved> {
    let started = Instant::now();
    let Some(items) = pasteboard.pasteboardItems() else {
        return Some(Vec::new());
    };
    let types: Vec<Vec<Retained<NSString>>> =
        items.iter().map(|item| item.types().to_vec()).collect();
    let names: Vec<String> = types
        .iter()
        .flatten()
        .map(|kind| kind.to_string())
        .collect();
    if !is_restorable(names.iter().map(String::as_str)) {
        tracing::info!("the clipboard holds a concealed or remote copy; it will not be put back");
        return None;
    }
    let mut saved = Vec::with_capacity(types.len());
    let mut total = 0usize;
    for (item, kinds) in items.iter().zip(types) {
        let mut entries = Vec::with_capacity(kinds.len());
        for kind in kinds {
            if abandoned.load(Ordering::SeqCst) || started.elapsed() > SAVE_BUDGET {
                tracing::info!("copying the clipboard took too long; it will not be put back");
                return None;
            }
            let Some(data) = item.dataForType(&kind) else {
                continue;
            };
            total += data.len();
            if total > MAX_SAVED_BYTES {
                tracing::info!("the clipboard is too large to put back after pasting");
                return None;
            }
            entries.push((kind, data));
        }
        saved.push(entries);
    }
    Some(saved)
}

/// Neither a password manager's concealed copy nor another device's clipboard.
fn is_restorable<'a>(mut types: impl Iterator<Item = &'a str>) -> bool {
    !types.any(|kind| kind == CONCEALED || kind == REMOTE)
}

/// Writes the text for this Mac only (not Universal Clipboard), marked transient and
/// concealed; the change count it leaves.
pub(super) fn write_transient(pasteboard: &NSPasteboard, text: &str) -> isize {
    pasteboard.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
    let item = NSPasteboardItem::new();
    // SAFETY: an extern static of AppKit, always set.
    let string_type = unsafe { NSPasteboardTypeString };
    item.setString_forType(&NSString::from_str(text), string_type);
    let empty = NSData::new();
    for marker in [TRANSIENT, CONCEALED] {
        item.setData_forType(&empty, &NSString::from_str(marker));
    }
    write_items(pasteboard, vec![item]);
    pasteboard.changeCount()
}

pub(super) fn put_back(pasteboard: &NSPasteboard, saved: &Saved) {
    pasteboard.clearContents();
    let items: Vec<Retained<NSPasteboardItem>> = saved
        .iter()
        .map(|entries| {
            let item = NSPasteboardItem::new();
            for (kind, data) in entries {
                item.setData_forType(data, kind);
            }
            item
        })
        .collect();
    if !items.is_empty() {
        write_items(pasteboard, items);
    }
}

fn write_items(pasteboard: &NSPasteboard, items: Vec<Retained<NSPasteboardItem>>) {
    let writers: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = items
        .into_iter()
        .map(ProtocolObject::from_retained)
        .collect();
    if !pasteboard.writeObjects(&NSArray::from_retained_slice(&writers)) {
        tracing::warn!("could not write the clipboard");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concealed_and_remote_copies_are_not_put_back() {
        let plain = ["public.utf8-plain-text", "public.html"];
        assert!(is_restorable(plain.into_iter()));
        assert!(is_restorable(std::iter::empty()));
        let password = ["public.utf8-plain-text", CONCEALED, TRANSIENT];
        assert!(!is_restorable(password.into_iter()));
        let from_iphone = ["public.png", REMOTE];
        assert!(!is_restorable(from_iphone.into_iter()));
        // Transient alone (a screenshot tool's copy) may go back.
        assert!(is_restorable(["public.png", TRANSIENT].into_iter()));
    }
}
