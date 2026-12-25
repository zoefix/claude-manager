//! Folders of the account's Linux as a card names them: as the person's computer does, so that
//! nobody who shows the card has to know how Linux calls them.

/// `folder` by its name on this computer, as a card has it: another than Linux has for it only on
/// Windows, and only for a folder of the computer's own.
pub fn as_here(folder: &str) -> String {
    on(folder, cfg!(windows))
}

fn on(folder: &str, is_windows: bool) -> String {
    let shared = folder.trim_end_matches('/');
    let here = is_windows.then(|| cm_model::windows_host_path(shared));
    here.flatten().unwrap_or_else(|| folder.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_of_the_computers_has_the_computers_name() {
        for (folder, here) in [
            ("/mnt/cm-host/c/Users/me/app", r"C:\Users\me\app"),
            ("/mnt/cm-host/c/Users/me/app/", r"C:\Users\me\app"),
            ("/mnt/cm-host/d", r"D:\"),
            ("/home/lab/work", "/home/lab/work"),
            ("/", "/"),
        ] {
            assert_eq!(on(folder, true), here);
            assert_eq!(on(folder, false), folder, "the Mac has Linux's names");
        }
    }
}
