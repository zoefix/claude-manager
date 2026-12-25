/// The system's name and version, such as `macOS 26.1 (25B78)` or what Windows' `ver` prints.
/// Blocking.
pub fn os_version() -> String {
    #[cfg(windows)]
    {
        let output = crate::child::command_prompt().and_then(|program| {
            crate::child::std_child_output(
                std::process::Command::new(program).args(["/d", "/c", "ver"]),
            )
        });
        output
            .ok()
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .map(|text| {
                text.trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(100)
                    .collect::<String>()
            })
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| "Windows".to_owned())
    }
    #[cfg(target_os = "linux")]
    {
        let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        release
            .lines()
            .find_map(|line| line.strip_prefix("PRETTY_NAME="))
            .map_or("Linux", |name| name.trim_matches('"'))
            .to_owned()
    }
    #[cfg(target_os = "macos")]
    {
        let plist = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist")
            .unwrap_or_default();
        match (
            plist_string(&plist, "ProductVersion"),
            plist_string(&plist, "ProductBuildVersion"),
        ) {
            (Some(version), Some(build)) => format!("macOS {version} ({build})"),
            (Some(version), None) => format!("macOS {version}"),
            _ => "macOS".to_owned(),
        }
    }
}

/// `<key>K</key><string>V</string>` in an XML property list.
#[cfg(target_os = "macos")]
fn plist_string(plist: &str, key: &str) -> Option<String> {
    let after = plist.split(&format!("<key>{key}</key>")).nth(1)?;
    let value = after.trim_start().strip_prefix("<string>")?;
    let value = value.split("</string>").next()?;
    let value: String = value.chars().filter(|c| !c.is_control()).take(64).collect();
    (!value.is_empty()).then_some(value)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn names_the_system_and_its_version() {
        let version = os_version();
        assert!(version.starts_with("macOS "), "{version}");
        assert!(version.chars().any(|c| c.is_ascii_digit()), "{version}");
    }

    #[test]
    fn reads_plain_strings_only() {
        let plist = "<dict><key>ProductVersion</key>\n\t<string>27.2</string><key>Other</key><integer>1</integer></dict>";
        assert_eq!(
            plist_string(plist, "ProductVersion").as_deref(),
            Some("27.2")
        );
        assert_eq!(plist_string(plist, "Other"), None);
        assert_eq!(plist_string(plist, "Missing"), None);
    }
}
