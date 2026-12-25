//! The user's own settings file: where the block goes, and what is refused.

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};

use tempfile::TempDir;

use super::fixtures::{PROGRAM, host};
use super::test_home::{BLOCK, Home, mode, names};
use super::*;

#[test]
fn the_block_goes_first_and_removing_it_restores_every_byte() {
    let originals: &[&[u8]] = &[
        b"Host work\n  User me\n",
        b"Host work\n  User me",
        b"Host work\r\n  User me\r\n",
        b"\xEF\xBB\xBFHost work\n  User me\n",
        b"\xEF\xBB\xBFHost work\r\n  User me",
        b"\xEF\xBB\xBF",
        b"\n\n",
    ];
    for original in originals {
        let home = Home::with_config(original);
        fs::set_permissions(home.files.user_config(), Permissions::from_mode(0o640)).unwrap();
        assert!(!home.files.is_included().unwrap());

        home.files.write_hosts(&[host("claude1", PROGRAM)]).unwrap();
        assert_eq!(home.config(), *original, "the folder alone changes nothing");
        assert!(home.files.add_include().unwrap());
        let added = home.config();
        let mark = if original.starts_with(b"\xEF\xBB\xBF") {
            3
        } else {
            0
        };
        let block = if original.windows(2).any(|pair| pair == b"\r\n") {
            BLOCK.replace('\n', "\r\n")
        } else {
            BLOCK.to_owned()
        };
        assert_eq!(added[..mark], original[..mark]);
        assert_eq!(added[mark..mark + block.len()], *block.as_bytes());
        assert_eq!(added[mark + block.len()..], original[mark..]);
        assert_eq!(mode(&home.files.user_config()), 0o640);
        assert!(home.files.is_included().unwrap());
        assert!(!home.files.add_include().unwrap(), "already there");
        assert_eq!(home.config(), added);

        home.files.remove().unwrap();
        assert_eq!(home.config(), *original);
        assert_eq!(mode(&home.files.user_config()), 0o640);
        assert_eq!(names(&home.path(".ssh")), ["config"], "nothing else stays");
        home.files.remove().unwrap();
        assert_eq!(home.config(), *original, "removing twice changes nothing");
    }
}

#[test]
fn creates_the_settings_file_and_deletes_it_only_while_it_holds_nothing_else() {
    let home = Home::new();
    home.files.check_user_config().unwrap();
    assert!(!home.files.is_included().unwrap());
    home.turn_on(&["claude1"]);
    assert_eq!(home.config(), BLOCK.as_bytes());
    assert_eq!(mode(&home.path(".ssh")), 0o700);
    assert_eq!(mode(&home.files.user_config()), 0o600);
    home.files.remove().unwrap();
    assert!(
        names(&home.path(".ssh")).is_empty(),
        "the folder itself stays"
    );

    home.turn_on(&["claude1"]);
    let mut edited = home.config();
    edited.extend_from_slice(b"Host mine\n");
    fs::write(home.files.user_config(), edited).unwrap();
    home.files.remove().unwrap();
    assert_eq!(
        home.config(),
        b"Host mine\n",
        "the user's lines keep the file"
    );

    let theirs = Home::with_config(b"");
    theirs.turn_on(&["claude1"]);
    theirs.files.remove().unwrap();
    assert_eq!(
        theirs.config(),
        b"",
        "an empty file of the user's own stays"
    );
}

#[test]
fn the_block_can_be_taken_back_while_the_folder_stays() {
    let home = Home::new();
    home.turn_on(&["claude1"]);
    let dir = home.files.managed_dir();
    assert!(dir.join("created-user-config").exists());
    assert!(home.files.remove_include().unwrap());
    assert!(
        !home.files.user_config().exists(),
        "created here, so deleted"
    );
    assert!(
        !home.files.remove_include().unwrap(),
        "nothing left to remove"
    );
    assert_eq!(names(&dir), ["config", "keys", "known_hosts"]);

    fs::write(home.files.user_config(), "").unwrap();
    assert!(home.files.add_include().unwrap());
    assert!(home.files.remove_include().unwrap());
    assert_eq!(home.config(), b"", "the user made this one, so it stays");
    assert!(dir.join("keys/claude1").exists());
}

#[test]
fn follows_links_only_inside_the_home_folder() {
    let home = Home::new();
    fs::create_dir_all(home.path("dotfiles/ssh")).unwrap();
    fs::create_dir(home.path(".ssh")).unwrap();
    fs::write(home.path("dotfiles/ssh/config"), "Host work\n").unwrap();
    symlink(home.path("dotfiles/ssh/config"), home.files.user_config()).unwrap();
    home.turn_on(&["claude1"]);
    assert!(
        fs::symlink_metadata(home.files.user_config())
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_to_string(home.path("dotfiles/ssh/config")).unwrap(),
        format!("{BLOCK}Host work\n")
    );
    assert_eq!(names(&home.path("dotfiles/ssh")), ["config"]);
    home.files.remove().unwrap();
    assert_eq!(
        fs::read(home.path("dotfiles/ssh/config")).unwrap(),
        b"Host work\n"
    );

    let elsewhere = TempDir::new().unwrap();
    let target = elsewhere.path().join("config");
    fs::write(&target, "Host claude1\n").unwrap();
    let outside = Home::new();
    fs::create_dir(outside.path(".ssh")).unwrap();
    symlink(&target, outside.files.user_config()).unwrap();
    for result in [
        outside.files.check_user_config(),
        outside.files.add_include().map(drop),
        outside.files.is_included().map(drop),
        outside.files.conflicting_aliases(&["claude1"]).map(drop),
    ] {
        let error = result.unwrap_err();
        assert!(
            matches!(error, SshConfigError::LinksOutsideHome { .. }),
            "{error}"
        );
        assert_eq!(error.path(), Some(outside.files.user_config().as_path()));
    }
    assert_eq!(fs::read(&target).unwrap(), b"Host claude1\n");
    assert_eq!(names(elsewhere.path()), ["config"]);
}

#[test]
fn a_settings_folder_that_links_outside_the_home_folder_gets_nothing() {
    let elsewhere = TempDir::new().unwrap();
    let home = Home::new();
    symlink(elsewhere.path(), home.path(".ssh")).unwrap();
    for result in [
        home.files.check_user_config(),
        home.files.add_include().map(drop),
        home.files.write_hosts(&[host("claude1", PROGRAM)]),
    ] {
        assert!(matches!(
            result,
            Err(SshConfigError::LinksOutsideHome { .. })
        ));
    }
    assert!(names(elsewhere.path()).is_empty());

    fs::write(elsewhere.path().join("config"), "Host work\n").unwrap();
    assert!(matches!(
        home.files.add_include(),
        Err(SshConfigError::LinksOutsideHome { .. })
    ));
    assert_eq!(names(elsewhere.path()), ["config"]);

    let inside = Home::new();
    fs::create_dir_all(inside.path("dotfiles/ssh")).unwrap();
    symlink(inside.path("dotfiles/ssh"), inside.path(".ssh")).unwrap();
    inside.turn_on(&["claude1"]);
    assert_eq!(
        names(&inside.path("dotfiles/ssh")),
        ["claude-manager.d", "config"]
    );
}

#[test]
fn refuses_files_it_could_not_replace_safely() {
    let linked = Home::with_config(b"Host work\n");
    fs::hard_link(linked.files.user_config(), linked.path("other-name")).unwrap();
    assert!(matches!(
        linked.files.add_include(),
        Err(SshConfigError::HardLinked { .. })
    ));
    assert_eq!(fs::read(linked.path("other-name")).unwrap(), b"Host work\n");

    let large = Home::with_config(&vec![b'#'; 1024 * 1024 + 1]);
    assert!(matches!(
        large.files.add_include(),
        Err(SshConfigError::TooLarge { .. })
    ));
    assert!(matches!(
        large.files.conflicting_aliases(&["claude1"]),
        Err(SshConfigError::TooLarge { .. })
    ));
    assert_eq!(large.config().len(), 1024 * 1024 + 1);
    let largest = Home::with_config(&vec![b'#'; 1024 * 1024 - BLOCK.len()]);
    largest.turn_on(&["claude1"]);
    assert_eq!(largest.config().len(), 1024 * 1024);
    largest.files.remove().unwrap();
    assert_eq!(largest.config().len(), 1024 * 1024 - BLOCK.len());
    let nearly = Home::with_config(&vec![b'#'; 1024 * 1024 - BLOCK.len() + 1]);
    assert!(
        matches!(
            nearly.files.add_include(),
            Err(SshConfigError::TooLarge { .. })
        ),
        "with the block it could not be read back to take the block out again"
    );
    assert_eq!(nearly.config().len(), 1024 * 1024 - BLOCK.len() + 1);

    let folder = Home::new();
    fs::create_dir_all(folder.files.user_config()).unwrap();
    assert!(matches!(
        folder.files.check_user_config(),
        Err(SshConfigError::NotAFile { .. })
    ));

    let read_only = Home::with_config(b"Host work\n");
    fs::set_permissions(read_only.files.user_config(), Permissions::from_mode(0o400)).unwrap();
    let error = read_only.files.add_include().unwrap_err();
    assert!(matches!(error, SshConfigError::Io { .. }), "{error}");
    assert_eq!(read_only.config(), b"Host work\n");

    let dangling = Home::new();
    fs::create_dir(dangling.path(".ssh")).unwrap();
    symlink(dangling.path("gone"), dangling.files.user_config()).unwrap();
    assert!(dangling.files.add_include().is_err());
    assert!(!dangling.path("gone").exists());
}

#[test]
fn finds_the_hosts_the_user_named_themselves() {
    let home = Home::new();
    assert!(
        home.files
            .conflicting_aliases(&["claude1"])
            .unwrap()
            .is_empty()
    );
    home.turn_on(&["claude1", "claude2"]);
    assert!(
        home.files
            .conflicting_aliases(&["claude1", "claude2"])
            .unwrap()
            .is_empty(),
        "Claude Manager's own sections are not the user's"
    );

    let mut config = home.config();
    config.extend_from_slice(b"Host work CLAUDE2\n  User me\nHost claude1?\nHost claude3 # old\n");
    fs::write(home.files.user_config(), config).unwrap();
    assert_eq!(
        home.files
            .conflicting_aliases(&["claude1", "claude2", "claude3", "claude4"])
            .unwrap(),
        ["claude2", "claude3"]
    );
}

#[test]
fn development_builds_keep_their_own_names_and_folder() {
    let slot = Slot::new(7).unwrap();
    assert_eq!(ssh_alias(Profile::Prod, slot), "claude7");
    assert_eq!(ssh_alias(Profile::Dev, slot), "claude7-dev");
    for (provider, name) in [(Provider::Claude, "claude7"), (Provider::Codex, "codex7")] {
        assert_eq!(ssh_name(Profile::Prod, slot, provider), name);
        assert_eq!(
            ssh_name(Profile::Dev, slot, provider),
            format!("{name}-dev")
        );
    }

    let home = Home::with_config(b"Host work\n");
    let dev = SshConfigFiles::new(home.dir.path(), Profile::Dev);
    assert_eq!(dev.managed_dir(), home.path(".ssh/claude-manager-dev.d"));
    home.turn_on(&["claude7"]);
    dev.write_hosts(&[host("claude7-dev", "/target/debug/cm")])
        .unwrap();
    assert!(dev.add_include().unwrap());
    let both = home.config();
    assert!(home.files.is_included().unwrap() && dev.is_included().unwrap());
    assert!(
        !home.files.add_include().unwrap(),
        "neither moves the other"
    );
    assert!(!dev.add_include().unwrap());
    assert_eq!(home.config(), both);
    let dev_config = fs::read_to_string(dev.managed_dir().join("config")).unwrap();
    assert!(dev_config.contains("IdentityFile \"~/.ssh/claude-manager-dev.d/keys/claude7-dev\""));

    home.files.remove().unwrap();
    assert!(dev.is_included().unwrap());
    assert_eq!(
        names(&home.path(".ssh")),
        ["claude-manager-dev.d", "config"]
    );
    dev.remove().unwrap();
    assert_eq!(home.config(), b"Host work\n");
}
