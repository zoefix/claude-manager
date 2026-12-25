//! What a phone that asked for `crew2` alone, and one that asked for neither, read of 協作, byte
//! for byte as the computer sent them before its third phone version: `crew2_bytes.json` was
//! recorded at e884998ea from the same inputs (`crew3_inputs.rs`), which hold what PR #8 and #9
//! added in every place a phone reads.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::crew3_inputs as input;
use super::{AccountModels, View};
use crate::crew::tests::{Fixture, fixture};
use crate::remote::testing::crew as sample;

const RECORDED: &str = include_str!("crew2_bytes.json");

async fn viewing(crew2: bool) -> (Fixture, View) {
    let fixture = fixture().await;
    let view = View {
        crew: Arc::clone(&fixture.crew),
        home: PathBuf::from(sample::HOME),
        claude: AccountModels::default(),
        crew2,
        crew3: false,
        crew4: false,
        codex: false,
    };
    (fixture, view)
}

fn local<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("as the crew has it")
}

fn written<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("JSON")
}

async fn reads(crew2: bool) -> BTreeMap<String, String> {
    let (_fixture, view) = viewing(crew2).await;
    let mut read = BTreeMap::new();
    read.insert("task".into(), written(&view.task(&local(input::task()))));
    read.insert(
        "detail".into(),
        written(&view.detail(&local(input::detail()))),
    );
    read.insert("goal".into(), written(&view.goal(&local(input::goal()))));
    read.insert(
        "project".into(),
        written(&view.project(&local(input::project()))),
    );
    read.insert(
        "worker".into(),
        written(&view.worker(&local(input::worker()))),
    );
    if !crew2 {
        return read;
    }
    // The second version's own methods, which only a phone with `crew2` calls.
    let items: Vec<cm_proto::CrewInboxItem> = local(input::inbox());
    let items: Vec<_> = items
        .iter()
        .map(|item| view.inbox_item("g1a2b3", item))
        .collect();
    read.insert("inbox".into(), written(&items));
    read.insert("watch".into(), written(&view.watch(&local(input::watch()))));
    let jobs: Vec<cm_proto::CrewJob> = local(input::jobs());
    let jobs: Vec<_> = jobs.iter().map(|job| view.job(job)).collect();
    read.insert("jobs".into(), written(&jobs));
    read.insert(
        "machines".into(),
        written(&view.machines(&local(input::machines()))),
    );
    read.insert(
        "digest".into(),
        written(&view.digest(&local(input::digest()))),
    );
    read
}

#[tokio::test]
async fn a_phone_without_crew3_reads_every_byte_as_before() {
    let mut read = BTreeMap::new();
    for (name, crew2) in [("crew2", true), ("first", false)] {
        for (what, text) in reads(crew2).await {
            read.insert(format!("{name} {what}"), text);
        }
    }
    let read = serde_json::to_value(read).expect("JSON");
    let recorded: Value = serde_json::from_str(RECORDED).unwrap_or_default();
    if read != recorded {
        let actual = std::env::temp_dir().join("crew2_bytes.actual.json");
        std::fs::write(&actual, serde_json::to_string_pretty(&read).expect("JSON"))
            .expect("written");
        panic!(
            "differs from what was recorded; what it read: {}",
            actual.display()
        );
    }
}
