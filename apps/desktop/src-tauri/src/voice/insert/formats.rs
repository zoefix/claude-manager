//! Windows: which clipboard formats to copy for putting back after the paste. Only real data
//! the system cannot make again: no GDI handles, no private or owner-drawn formats, no OLE
//! object links, and none of the formats Windows synthesizes from another one on the clipboard.
//! Content a password manager marked as not for clipboard tools is not put back at all.

/// `CF_*` numbers.
const CF_TEXT: u32 = 1;
const CF_OEMTEXT: u32 = 7;
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_LOCALE: u32 = 16;
const CF_DIBV5: u32 = 17;
/// Handles that are not global memory blocks: bitmap, metafile picture, palette, enhanced
/// metafile, and the owner-display ones.
const HANDLE_FORMATS: [u32; 9] = [2, 3, 9, 14, 0x80, 0x81, 0x82, 0x83, 0x8E];
/// `CF_PRIVATEFIRST` to `CF_GDIOBJLAST`: an app's own handles and GDI objects.
const PRIVATE_FORMATS: std::ops::RangeInclusive<u32> = 0x200..=0x3FF;
/// Registered by password managers and other apps that keep their copies from clipboard tools
/// and history.
const SENSITIVE: [&str; 3] = [
    "ExcludeClipboardContentFromMonitorProcessing",
    "Clipboard Viewer Ignore",
    "CanIncludeInClipboardHistory",
];
/// OLE's: references to live objects in the app that copied them.
const OLE: [&str; 10] = [
    "Object Descriptor",
    "Link Source Descriptor",
    "Embed Source",
    "Link Source",
    "Embedded Object",
    "OLE Private Data",
    "Ole Private Data",
    "Native",
    "OwnerLink",
    "ObjectLink",
];

/// A clipboard format on offer: its number and, for a registered one, its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Offered {
    pub(crate) format: u32,
    pub(crate) name: Option<String>,
}

/// The formats to copy, in the clipboard's order; `None` when the clipboard must not be put
/// back.
pub(crate) fn to_save(offered: &[Offered]) -> Option<Vec<u32>> {
    let names = || offered.iter().filter_map(|format| format.name.as_deref());
    if names().any(|name| SENSITIVE.contains(&name)) {
        return None;
    }
    let has = |wanted: u32| offered.iter().any(|format| format.format == wanted);
    let is_synthesized = |format: u32| match format {
        CF_TEXT | CF_OEMTEXT | CF_LOCALE => has(CF_UNICODETEXT),
        CF_DIB => has(CF_DIBV5),
        _ => false,
    } || (format == CF_OEMTEXT && has(CF_TEXT));
    Some(
        offered
            .iter()
            .filter(|offer| {
                !HANDLE_FORMATS.contains(&offer.format)
                    && !PRIVATE_FORMATS.contains(&offer.format)
                    && !is_synthesized(offer.format)
                    && !offer
                        .name
                        .as_deref()
                        .is_some_and(|name| OLE.contains(&name))
            })
            .map(|offer| offer.format)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standard(format: u32) -> Offered {
        Offered { format, name: None }
    }

    fn registered(format: u32, name: &str) -> Offered {
        Offered {
            format,
            name: Some(name.to_owned()),
        }
    }

    #[test]
    fn keeps_real_data_and_leaves_what_windows_makes_again() {
        // Text from Notepad: Unicode text with the forms Windows makes from it.
        let text = [standard(13), standard(16), standard(1), standard(7)];
        assert_eq!(to_save(&text), Some(vec![13]));
        // An old app that wrote only ANSI text keeps it, without the OEM copy.
        assert_eq!(
            to_save(&[standard(1), standard(7), standard(16)]),
            Some(vec![1, 16])
        );
        // A screenshot: DIBV5 is real, the bitmap and DIB come from it.
        let image = [standard(17), standard(2), standard(8)];
        assert_eq!(to_save(&image), Some(vec![17]));
        assert_eq!(to_save(&[standard(8), standard(2)]), Some(vec![8]));
    }

    #[test]
    fn leaves_handles_private_formats_and_ole_links() {
        let offered = [
            registered(0xC0A1, "HTML Format"),
            standard(14),
            standard(3),
            standard(0x80),
            standard(0x200),
            standard(0x3FF),
            registered(0xC00B, "Object Descriptor"),
            registered(0xC013, "OLE Private Data"),
            registered(0xC0B2, "PNG"),
            standard(15),
        ];
        assert_eq!(to_save(&offered), Some(vec![0xC0A1, 0xC0B2, 15]));
    }

    #[test]
    fn a_password_managers_copy_is_never_put_back() {
        for marker in SENSITIVE {
            let offered = [standard(13), registered(0xC100, marker)];
            assert_eq!(to_save(&offered), None, "{marker}");
        }
        assert_eq!(to_save(&[]), Some(Vec::new()));
    }
}
