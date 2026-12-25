use std::io::IsTerminal;
use std::str::FromStr;

use cm_model::{ClaudeVersion, Color, Instance, Provider, Proxy};
use cm_proto::method;
use cm_proto::{
    ApiError, ClaudeVersionChange, DeleteInstance, Event, InstancePatch, InstanceState,
    InstanceTarget, InstanceView, NewInstance, ResourcesPatch, StartInstance, StopInstance,
    UpdateInstance,
};

use super::providers;
use crate::app::{App, Failure};
use crate::cli::{AccountSettings, Switch, Targets};
use crate::i18n::Texts;
use crate::labels;
use crate::output::{DIM, Table};
use crate::terminal::{BootSpinner, prompt_line};
use crate::units::{parse_gibibytes, parse_mebibytes};

pub(crate) async fn list(app: &mut App, json: bool) -> Result<i32, Failure> {
    let instances = app.call::<method::InstanceList>(()).await?;
    if json {
        let text = serde_json::to_string_pretty(&instances)
            .map_err(|error| Failure::Api(ApiError::internal(error.to_string())))?;
        println!("{text}");
        return Ok(0);
    }
    let proxies = app.call::<method::ProxyList>(()).await?;
    let texts = app.texts();
    if instances.is_empty() {
        println!("{}", texts.get("list.empty"));
    } else {
        anstream::print!("{}", accounts_table(texts, &instances, &proxies).render());
    }
    Ok(0)
}

pub(crate) fn accounts_table(texts: Texts, instances: &[InstanceView], proxies: &[Proxy]) -> Table {
    // Without an account that has it, the list says nothing of Codex.
    let has_codex = instances.iter().any(|view| view.status.codex.is_some());
    let headers = [
        "list.account",
        "list.command",
        "list.status",
        "list.proxy",
        "list.sessions",
        "list.signed_in",
    ]
    .into_iter()
    .chain(has_codex.then_some("list.codex"))
    .map(|key| texts.get(key).to_owned())
    .collect();
    let nothing = || "—".to_owned();
    let mut table = Table::new(headers);
    for view in instances {
        // A hidden proxy is managed by the company; the daemon never says where it is.
        let proxy = if view.proxy_hidden {
            texts.get("list.proxy_managed").to_owned()
        } else {
            view.instance
                .proxy_id
                .and_then(|id| proxies.iter().find(|proxy| proxy.id == id))
                .map_or_else(nothing, |proxy| proxy.name.to_string())
        };
        let mut row = vec![
            view.instance.name.to_string(),
            view.instance.command(),
            labels::state(texts, &view.status.state),
            proxy,
            view.status.sessions.to_string(),
            view.status.signed_in_as.clone().unwrap_or_else(nothing),
        ];
        if has_codex {
            let codex = view.status.codex.as_ref();
            row.push(codex.map_or_else(nothing, |codex| labels::codex(texts, codex)));
        }
        table.push(row);
    }
    table
}

pub(crate) async fn create(
    app: &mut App,
    name: String,
    proxy: &str,
    with: &[Provider],
    settings: &AccountSettings,
) -> Result<i32, Failure> {
    let texts = app.texts();
    let proxy = find_proxy(app, proxy).await?;
    let params = NewInstance {
        name,
        proxy_id: Some(proxy.id),
        color: parse_color(texts, settings.color.as_deref())?,
        timezone: settings.timezone.clone(),
        locale: settings.locale.clone(),
        follow_proxy_region: None,
        resources: resources(texts, settings)?,
        // Pooling conversations breaks the isolation between accounts; never by default.
        share_sessions: false,
        sync_host_sessions: settings.sync_host_sessions.is_none_or(Switch::is_on),
        claude_version: claude_version_choice(settings)?.map(|version| version.to_string()),
        has_claude: with.is_empty() || with.contains(&Provider::Claude),
        has_codex: with.contains(&Provider::Codex),
    };
    let view = app.call::<method::InstanceCreate>(params).await?;
    println!("{}", created(app.texts(), &view.instance));
    Ok(0)
}

/// The new account and the command of each agent it has.
fn created(texts: Texts, account: &Instance) -> String {
    let name = &account.name;
    if account.has_claude && account.has_codex {
        let [claude, codex] = Provider::ALL.map(|provider| account.slot.command(provider));
        return texts.format(
            "create.done_both",
            &[("name", name), ("claude", &claude), ("codex", &codex)],
        );
    }
    let command = account.command();
    texts.format("create.done", &[("name", name), ("command", &command)])
}

/// What `cm edit` changes beside the settings `cm create` also takes.
pub(crate) struct Changes {
    pub(crate) name: Option<String>,
    pub(crate) proxy: Option<String>,
    pub(crate) provider: Option<providers::Change>,
    pub(crate) lan_access: Option<Switch>,
    /// `ID=on|off`, as typed.
    pub(crate) launch_options: Vec<String>,
    pub(crate) task_limit: Option<cm_proto::TaskLimitChange>,
}

pub(crate) async fn edit(
    app: &mut App,
    account: &str,
    settings: &AccountSettings,
    changes: Changes,
) -> Result<i32, Failure> {
    let Changes {
        name,
        proxy,
        provider,
        lan_access,
        launch_options,
        task_limit,
    } = changes;
    let texts = app.texts();
    let current = get(app, account).await?;
    let proxy_id = match proxy {
        Some(proxy) => Some(find_proxy(app, &proxy).await?.id),
        None => None,
    };
    let claude_options =
        super::launch_options::changed(app, &current.instance.claude_options, &launch_options)
            .await?;
    let has_new_options = claude_options
        .as_ref()
        .is_some_and(|options| *options != current.instance.claude_options);
    let patch = InstancePatch {
        name,
        color: parse_color(texts, settings.color.as_deref())?,
        proxy_id,
        timezone: settings.timezone.clone(),
        locale: settings.locale.clone(),
        resources: resources(texts, settings)?,
        sync_host_sessions: settings.sync_host_sessions.map(Switch::is_on),
        lan_access: lan_access.map(Switch::is_on),
        claude_options,
        task_limit,
        claude_version: settings
            .claude_version
            .as_ref()
            .map(|_| claude_version_choice(settings))
            .transpose()?
            .map(|choice| match choice {
                Some(version) => ClaudeVersionChange::Pin(version.to_string()),
                None => ClaudeVersionChange::Latest,
            }),
        ..InstancePatch::default()
    };
    if let Some(change) = provider {
        // First: what else is changed may be a setting of what is added.
        providers::change(app, &current, change).await?;
        if patch == InstancePatch::default() {
            return Ok(0);
        }
    }
    let view = app
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: current.instance.id,
            patch,
        })
        .await?;
    let texts = app.texts();
    println!(
        "{}",
        texts.format("edit.done", &[("name", &view.instance.name)])
    );
    if view.status.pending_restart {
        let hint = texts.format("edit.restart", &[("command", &view.instance.command())]);
        anstream::println!("{DIM}{hint}{DIM:#}");
    }
    if has_new_options {
        let hint = texts.get("launch_option.new_sessions");
        anstream::println!("{DIM}{hint}{DIM:#}");
    }
    Ok(0)
}

pub(crate) async fn delete(
    app: &mut App,
    account: &str,
    confirm: Option<String>,
    delete_proxy: bool,
) -> Result<i32, Failure> {
    let view = get(app, account).await?;
    let texts = app.texts();
    let command = view.instance.command();
    let confirm = match confirm {
        Some(confirm) => confirm,
        None if std::io::stdin().is_terminal() && std::io::stderr().is_terminal() => {
            let question = texts.format(
                "delete.prompt",
                &[("name", &view.instance.name), ("command", &command)],
            );
            prompt_line(&question).map_err(|error| Failure::Message(error.to_string()))?
        }
        None => {
            return Err(Failure::Message(
                texts.format("delete.needs_confirm", &[("command", &command)]),
            ));
        }
    };
    app.call::<method::InstanceDelete>(DeleteInstance {
        id: view.instance.id,
        confirm,
        delete_proxy,
    })
    .await?;
    println!(
        "{}",
        app.texts()
            .format("delete.done", &[("name", &view.instance.name)])
    );
    Ok(0)
}

pub(crate) async fn start(app: &mut App, targets: &Targets) -> Result<i32, Failure> {
    let accounts = targets_of(app, targets).await?;
    let texts = app.texts();
    let client = app.client().await?;
    let mut events = client.subscribe(None).await?;
    for view in accounts {
        let spinner = BootSpinner::new(texts, &view.instance.name.to_string());
        let id = view.instance.id;
        let starting = client.call::<method::InstanceStart>(StartInstance {
            instance: id.to_string(),
            wait: true,
        });
        tokio::pin!(starting);
        let status = loop {
            tokio::select! {
                status = &mut starting => break status,
                Some(event) = events.next_event() => {
                    if let Event::InstanceStatus(change) = event
                        && change.instance == id
                        && let InstanceState::Starting { phase } = change.status.state
                    {
                        spinner.phase(phase);
                    }
                }
            }
        };
        spinner.finish();
        status?;
        println!(
            "{}",
            texts.format("start.done", &[("name", &view.instance.name)])
        );
    }
    Ok(0)
}

pub(crate) async fn stop(app: &mut App, targets: &Targets, force: bool) -> Result<i32, Failure> {
    let accounts = targets_of(app, targets).await?;
    for view in accounts {
        app.call::<method::InstanceStop>(StopInstance {
            instance: view.instance.id.to_string(),
            force,
        })
        .await?;
        println!(
            "{}",
            app.texts()
                .format("stop.done", &[("name", &view.instance.name)])
        );
    }
    Ok(0)
}

pub(crate) async fn restart(app: &mut App, targets: &Targets) -> Result<i32, Failure> {
    let accounts = targets_of(app, targets).await?;
    for view in accounts {
        app.call::<method::InstanceRestart>(StartInstance {
            instance: view.instance.id.to_string(),
            wait: true,
        })
        .await?;
        println!(
            "{}",
            app.texts()
                .format("start.done", &[("name", &view.instance.name)])
        );
    }
    Ok(0)
}

pub(crate) async fn get(app: &mut App, account: &str) -> Result<InstanceView, Failure> {
    app.call::<method::InstanceGet>(InstanceTarget {
        instance: account.to_owned(),
    })
    .await
}

pub(crate) async fn targets_of(
    app: &mut App,
    targets: &Targets,
) -> Result<Vec<InstanceView>, Failure> {
    match &targets.account {
        Some(account) => Ok(vec![get(app, account).await?]),
        None => app.call::<method::InstanceList>(()).await,
    }
}

/// A proxy by id or name (case-insensitive).
pub(crate) async fn find_proxy(app: &mut App, reference: &str) -> Result<Proxy, Failure> {
    let proxies = app.call::<method::ProxyList>(()).await?;
    proxies
        .into_iter()
        .find(|proxy| {
            proxy.id.to_string() == reference
                || proxy.name.as_str().eq_ignore_ascii_case(reference.trim())
        })
        .ok_or_else(|| Failure::Api(ApiError::not_found("proxy", reference)))
}

/// `--claude-version`, checked here as the daemon checks it: a release, or `None` for
/// `latest` or when it was not given.
fn claude_version_choice(settings: &AccountSettings) -> Result<Option<ClaudeVersion>, Failure> {
    let Some(text) = settings.claude_version.as_deref() else {
        return Ok(None);
    };
    ClaudeVersion::parse_choice(text)
        .map_err(|problem| Failure::Api(ApiError::claude_version(text, problem)))
}

fn parse_color(texts: Texts, color: Option<&str>) -> Result<Option<Color>, Failure> {
    color
        .map(|color| {
            Color::from_str(color).map_err(|_unknown| {
                Failure::Message(texts.format("color.invalid", &[("color", &color)]))
            })
        })
        .transpose()
}

fn resources(texts: Texts, settings: &AccountSettings) -> Result<ResourcesPatch, Failure> {
    let size = |value: &Option<String>, parse: fn(&str) -> Option<u32>| {
        value
            .as_deref()
            .map(|text| {
                parse(text).ok_or_else(|| {
                    Failure::Message(texts.format("size.invalid", &[("value", &text)]))
                })
            })
            .transpose()
    };
    Ok(ResourcesPatch {
        cpus: settings.cpus,
        memory_mib: size(&settings.memory, parse_mebibytes)?,
        disk_gib: size(&settings.disk, parse_gibibytes)?,
    })
}

#[cfg(test)]
mod tests {
    use cm_model::{
        Environment, HardwareProfile, Instance, InstanceId, InstanceName, Language, Locale,
        ProxyId, Resources, Slot, Timezone,
    };
    use cm_proto::{CodexSetup, CodexSignIn, CodexStatus, InstanceStatus};
    use jiff::Timestamp;

    use super::*;
    use crate::output::BOLD;

    fn view(name: &str, proxy_hidden: bool) -> InstanceView {
        InstanceView {
            instance: Instance {
                id: InstanceId::generate(),
                slot: Slot::FIRST,
                name: InstanceName::parse(name).unwrap(),
                color: Color::Blue,
                proxy_id: Some(ProxyId::generate()),
                environment: Environment {
                    timezone: Timezone::utc(),
                    locale: Locale::parse("en_US.UTF-8").unwrap(),
                },
                resources: Resources::DEFAULT,
                hardware: HardwareProfile::default(),
                proxy_location_override: None,
                follow_proxy_region: Some(false),
                is_timezone_settled: true,
                share_sessions: false,
                sync_host_sessions: false,
                lan_access: false,
                claude_options: Vec::new(),
                task_limit: None,
                build_place: Default::default(),
                engine: Default::default(),
                has_claude: true,
                has_codex: false,
                claude_version: None,
                avatar: None,
                disk_location: None,
                sort_order: 0,
                created_at: Timestamp::UNIX_EPOCH,
                updated_at: Timestamp::UNIX_EPOCH,
            },
            status: InstanceStatus::stopped(Timestamp::UNIX_EPOCH),
            proxy_hidden,
            managed: proxy_hidden,
        }
    }

    fn version_choice(text: Option<&str>) -> Result<Option<ClaudeVersion>, Failure> {
        let settings = AccountSettings {
            cpus: None,
            memory: None,
            disk: None,
            timezone: None,
            locale: None,
            color: None,
            sync_host_sessions: None,
            claude_version: text.map(str::to_owned),
        };
        claude_version_choice(&settings)
    }

    #[test]
    fn the_claude_code_version_is_checked_before_asking_the_daemon() {
        assert!(matches!(version_choice(None), Ok(None)));
        assert!(matches!(version_choice(Some("latest")), Ok(None)));
        assert!(matches!(
            version_choice(Some("2.1.330")),
            Ok(Some(version)) if version.to_string() == "2.1.330"
        ));
        for (text, code) in [
            ("2.1", cm_proto::ErrorCode::InvalidClaudeVersion),
            ("v2.1.330", cm_proto::ErrorCode::InvalidClaudeVersion),
            ("2.1.324", cm_proto::ErrorCode::ClaudeVersionTooOld),
        ] {
            let Err(Failure::Api(error)) = version_choice(Some(text)) else {
                panic!("{text} is refused");
            };
            assert_eq!(error.code, code, "{text}");
        }
        // Shown from the shared catalog, in the user's language.
        let Err(Failure::Api(error)) = version_choice(Some("2.1.300")) else {
            panic!("too old");
        };
        let text = cm_proto::catalog::describe(&error, Language::ZhTw);
        assert!(text.title.contains("2.1.300"), "{}", text.title);
        assert!(text.hint.contains("2.1.325"), "{}", text.hint);
    }

    /// An account signed in to Claude as `claude`, with its Codex if it has one.
    fn signed_in(name: &str, claude: Option<&str>, codex: Option<CodexStatus>) -> InstanceView {
        let mut view = view(name, false);
        view.status.signed_in_as = claude.map(str::to_owned);
        view.status.codex = codex;
        view
    }

    fn codex(setup: CodexSetup, sign_in: CodexSignIn) -> CodexStatus {
        CodexStatus {
            setup,
            version: None,
            sign_in,
            signing_in: None,
        }
    }

    #[test]
    fn a_list_without_codex_is_the_one_it_always_was() {
        let accounts = [
            signed_in("Work", Some("me@example.com"), None),
            signed_in("Home", None, None),
        ];
        let english = accounts_table(Texts::new(Language::En), &accounts, &[]).render();
        assert_eq!(
            english,
            format!(
                "{BOLD}ACCOUNT  COMMAND  STATUS   PROXY  SESSIONS  SIGNED IN AS{BOLD:#}\n\
                 Work     claude1  Stopped  —      0         me@example.com\n\
                 Home     claude1  Stopped  —      0         —\n"
            )
        );
        let simplified = accounts_table(Texts::new(Language::ZhCn), &accounts, &[]).render();
        assert_eq!(
            simplified,
            format!(
                "{BOLD}账号  命令     状态    代理服务器  会话  登录账号{BOLD:#}\n\
                 Work  claude1  已停止  —           0     me@example.com\n\
                 Home  claude1  已停止  —           0     —\n"
            )
        );
    }

    #[test]
    fn each_provider_has_a_column_once_an_account_has_codex() {
        let zoe = CodexSignIn::SignedIn {
            email: Some("zoe@example.com".to_owned()),
            plan: Some("plus".to_owned()),
            is_key: false,
        };
        let accounts = [
            signed_in("Work", Some("me@example.com"), None),
            signed_in("Lab", None, Some(codex(CodexSetup::Ready, zoe))),
        ];
        let list = accounts_table(Texts::new(Language::En), &accounts, &[]).render();
        assert_eq!(
            list,
            format!(
                "{BOLD}ACCOUNT  COMMAND  STATUS   PROXY  SESSIONS  SIGNED IN AS    CODEX{BOLD:#}\n\
                 Work     claude1  Stopped  —      0         me@example.com  —\n\
                 Lab      claude1  Stopped  —      0         —               zoe@example.com\n"
            )
        );
    }

    #[test]
    fn a_codex_nobody_is_named_in_says_why() {
        let signed_in = |is_key| CodexSignIn::SignedIn {
            email: None,
            plan: None,
            is_key,
        };
        let failed = CodexSetup::Failed {
            error: ApiError::internal("no room"),
        };
        for (setup, sign_in, said) in [
            (CodexSetup::Ready, signed_in(true), "API key"),
            (CodexSetup::Ready, signed_in(false), "Signed in"),
            (CodexSetup::Ready, CodexSignIn::SignedOut, "Not signed in"),
            (
                CodexSetup::Ready,
                CodexSignIn::Ended {
                    email: Some("zoe@example.com".to_owned()),
                },
                "Needs to sign in again",
            ),
            (
                CodexSetup::Waiting,
                CodexSignIn::Unread,
                "Not installed yet",
            ),
            (
                CodexSetup::Installing { percent: Some(4) },
                CodexSignIn::Unread,
                "Installing",
            ),
            (failed, CodexSignIn::Unread, "Not working"),
            (CodexSetup::Ready, CodexSignIn::Unread, "Sign-in unknown"),
            (CodexSetup::Unknown, CodexSignIn::Unknown, "Sign-in unknown"),
        ] {
            let status = codex(setup, sign_in);
            let texts = Texts::new(Language::En);
            assert_eq!(labels::codex(texts, &status), said, "{status:?}");
        }
    }

    #[test]
    fn a_hidden_proxy_is_shown_as_managed_and_nothing_more() {
        for language in [Language::En, Language::ZhTw] {
            let texts = Texts::new(language);
            let table =
                accounts_table(texts, &[view("Work", true), view("Home", false)], &[]).render();
            assert!(table.contains(texts.get("list.proxy_managed")), "{table}");
            assert!(!table.contains("managed-"), "{table}");
        }
    }
}
