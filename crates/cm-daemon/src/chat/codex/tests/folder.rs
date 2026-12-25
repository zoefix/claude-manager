//! The folder of a conversation where Linux names it otherwise than this computer does, as on
//! Windows: each is only ever told its own name for it.

use std::path::Path;

use pretty_assertions::assert_eq;

use super::replay::{Recording, TALK, play};
use super::rig::{Rig, new};
use super::worktree::{made, new_in, tree_in};
use crate::chat::runners::WorktreeLaunch;

const HERE: &str = r"C:\Users\me\app";
const IN_LINUX: &str = "/mnt/cm-host/c/Users/me/app";

#[tokio::test(start_paused = true)]
async fn linux_hears_its_own_name_and_this_computer_keeps_the_one_it_has() {
    let mut rig = Rig::in_folder(HERE);
    let talk = rig.start(new());
    let recording = Recording::of(TALK).up_to(|asked| asked["method"] == "turn/start");
    let playing = tokio::spawn(play(rig.relay().await, recording));
    assert_eq!(talk.is_open().await.cwd, HERE);
    // Which servers it has goes by the folder here; their programs start in Linux.
    let asked = rig.servers.asked();
    assert_eq!(asked[0].folder, Path::new(HERE));
    assert_eq!(asked[0].cwd, IN_LINUX);
    assert_eq!(rig.accounts.opens_in(), [IN_LINUX]);
    talk.say("k1", "hello").await;
    talk.after(1).await;
    assert_eq!(talk.now().cwd, HERE);
    // As with Claude, whose bridge says where it is.
    assert_eq!(talk.snapshot().await.cwd, IN_LINUX);
    talk.runner.close().await;

    let played = playing.await.unwrap().checked();
    assert_eq!(played.init["cwd"], IN_LINUX);
    let mut written = played.written.iter();
    let opened = written.find(|line| line["method"] == "thread/start");
    assert_eq!(opened.unwrap()["params"]["cwd"], IN_LINUX);
    for line in std::iter::once(&played.init).chain(&played.written) {
        assert!(!line.to_string().contains(r"C:\\"), "{line}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_worktree_goes_by_its_path_there_and_by_its_name_here() {
    let mut rig = Rig::in_folder(HERE);
    let tree = tree_in(IN_LINUX);
    let talk = rig.start(new_in(WorktreeLaunch::default()));
    let recording = Recording::of(TALK)
        .up_to(|asked| asked["method"] == "thread/start")
        .in_worktree(made(&tree));
    let playing = tokio::spawn(play(rig.relay().await, recording));
    let status = talk.is_open().await;
    assert_eq!(status.cwd, HERE);
    assert_eq!(status.worktree.as_deref(), Some("calm-river"));
    assert_eq!(talk.snapshot().await.cwd, tree);
    // What it is looked for by when the conversation starts again.
    let saved = rig.saved(|saved| saved.made_worktree.is_some()).await;
    assert_eq!(saved.made_worktree.as_deref(), Some(tree.as_str()));
    talk.runner.close().await;
    let played = playing.await.unwrap().checked();
    assert_eq!(played.init["cwd"], IN_LINUX);
    assert_eq!(played.written[0]["params"]["cwd"], tree);
}
