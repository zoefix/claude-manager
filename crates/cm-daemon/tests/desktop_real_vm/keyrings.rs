//! The keyring passwords of the accounts a person makes in the app while a daemon serves it. The
//! keychain would keep them across daemon runs; the secrets here are in memory, so each goes to
//! a file of the run's own folder, for its owner only, and the next run gives it back. It goes
//! with its account.

use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_client::Client;
use cm_model::{Instance, Profile};
use cm_platform::{MemoryStore, Paths, SecretStore};
use cm_proto::method;
use cm_store::Store;

use crate::home::Home;

const LOOK_AGAIN: Duration = Duration::from_secs(5);

pub struct Keyrings {
    folder: PathBuf,
    /// The daemon's.
    database: PathBuf,
}

impl Keyrings {
    pub fn new(home: &Home) -> Self {
        let folder = home.aux.join("keyrings");
        std::fs::create_dir_all(&folder).unwrap();
        let database = Paths::with_root(Profile::Dev, home.root.clone()).state_db();
        Self { folder, database }
    }

    /// What an earlier run kept, for the accounts that are still there; how many. The daemon has
    /// to have them from its first moment, so its database is asked who is there.
    pub fn give(&self, secrets: &MemoryStore) -> usize {
        if self.kept().is_empty() {
            return 0;
        }
        let store = Store::open(&self.database).unwrap();
        self.forget_all_but(&names(&store.list_instances().unwrap()));
        let kept = self.kept();
        for account in &kept {
            let password = std::fs::read(self.folder.join(account)).unwrap();
            secrets.set_desktop_keyring(account, &password).unwrap();
        }
        kept.len()
    }

    /// Until dropped: a password is made when a person first opens a window of the account, and
    /// is gone once they deleted it.
    pub async fn keep(self, client: Client, secrets: Arc<MemoryStore>) {
        loop {
            // Without an answer nobody is known to be gone.
            if let Ok(views) = client.call::<method::InstanceList>(()).await {
                let there = names(views.iter().map(|view| &view.instance));
                for account in &there {
                    if let Some(password) = secrets.desktop_keyring(account).unwrap() {
                        self.save(account, &password);
                    }
                }
                self.forget_all_but(&there);
            }
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    }

    fn kept(&self) -> Vec<String> {
        let files = std::fs::read_dir(&self.folder).unwrap().flatten();
        files
            .map(|file| file.file_name().into_string().unwrap())
            .collect()
    }

    fn forget_all_but(&self, there: &BTreeSet<String>) {
        for account in self.kept() {
            if !there.contains(&account) {
                std::fs::remove_file(self.folder.join(account)).unwrap();
            }
        }
    }

    fn save(&self, account: &str, password: &[u8]) {
        let place = self.folder.join(account);
        if place.exists() {
            return;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&place)
            .unwrap();
        file.write_all(password).unwrap();
    }
}

fn names<'a>(accounts: impl IntoIterator<Item = &'a Instance>) -> BTreeSet<String> {
    let ids = accounts.into_iter().map(|account| account.id.to_string());
    ids.collect()
}
