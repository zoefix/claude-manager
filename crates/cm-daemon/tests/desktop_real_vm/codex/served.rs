//! The daemon `serve_for_the_app` runs, from outside, as the app's window is its client.

use std::path::PathBuf;
use std::sync::Arc;

use cm_client::{Client, ConnectOptions};
use cm_model::Profile;
use cm_platform::Paths;
use cm_proto::{AddFolder, ClientKind, NewInstance, NewProxy, ResourcesPatch, method};

use super::account::Account;
use super::delete_account;
use crate::home::Home;
use crate::report::Report;

/// A command to run at a moment worth a look, which is its first argument: pictures of the app, say.
const MEANWHILE: &str = "CM_CHAIN_MEANWHILE";

pub struct Served {
    pub home: Home,
    pub report: Arc<Report>,
    pub options: ConnectOptions,
    pub client: Client,
}

impl Served {
    pub async fn find(name: &str, title: &str) -> Self {
        let home = Home::from_env();
        let report = Report::create(&home.aux.join(format!("codex-{name}.txt")), title);
        let paths = Paths::with_root(Profile::Dev, home.root.clone());
        let options = ConnectOptions::existing(ClientKind::Gui, paths.socket());
        let client = Client::connect(&options).await.expect("run `serve` first");
        Self {
            home,
            report: Arc::new(report),
            options,
            client,
        }
    }

    /// A new account of that name with Codex, in place of the one before, as a person makes one:
    /// behind a proxy they gave by its share link (`CM_CHAIN_LINK`), by the proxy's time zone, and
    /// with the folder they chose.
    pub async fn new_account(&self, name: &str, has_claude: bool) -> Account {
        let link = std::env::var("CM_CHAIN_LINK").expect("CM_CHAIN_LINK: a proxy's share link");
        delete_account(&self.client, name, true, &self.report).await;
        let proxy = NewProxy {
            name: format!("{name} proxy"),
            host: String::new(),
            port: 0,
            credentials: None,
            link: Some(link),
            front: None,
        };
        let proxy = self.client.call::<method::ProxyCreate>(proxy).await;
        let new = NewInstance {
            name: name.into(),
            proxy_id: Some(proxy.unwrap().id),
            color: None,
            timezone: None,
            locale: None,
            follow_proxy_region: Some(true),
            resources: ResourcesPatch::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            has_claude,
            has_codex: true,
        };
        let created = self.client.call::<method::InstanceCreate>(new).await;
        let instance = created.unwrap().instance;
        let chosen = AddFolder {
            path: self.folder().to_str().unwrap().into(),
            instances: vec![instance.id.to_string()],
            replace: false,
        };
        self.client.call::<method::FolderAdd>(chosen).await.unwrap();
        self.report
            .line(format!("the new account is {}", instance.command()));
        Account::watch(self.options.clone(), instance.id, &self.report).await
    }

    /// The account of that name, which an earlier part made.
    pub async fn account(&self, name: &str) -> Account {
        let views = self.client.call::<method::InstanceList>(()).await.unwrap();
        let mut views = views.iter();
        let there = views.find(|view| view.instance.name.as_str() == name);
        let id = there.expect("run `codex link` first").instance.id;
        Account::watch(self.options.clone(), id, &self.report).await
    }

    /// The folder the person chose for it, `CM_CHAIN_FOLDER`, or the shared one.
    pub fn folder(&self) -> PathBuf {
        let chosen = std::env::var_os("CM_CHAIN_FOLDER");
        chosen.map_or_else(|| self.home.share(), PathBuf::from)
    }
}

/// Runs the person's command, where they gave one, and waits for it.
pub async fn meanwhile(report: &Report, moment: &str) {
    let Ok(command) = std::env::var(MEANWHILE) else {
        return;
    };
    let mut shell = tokio::process::Command::new("/bin/sh");
    shell
        .arg("-c")
        .arg(format!("{command} \"$1\""))
        .args(["sh", moment]);
    let ended = match cm_platform::spawn_child(&mut shell) {
        Ok(mut child) => child.wait().await,
        Err(error) => Err(error),
    };
    report.line(format!("meanwhile, {moment}: {ended:?}"));
}
