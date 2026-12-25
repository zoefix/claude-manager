//! Every server as offered: settings filled in from this computer's environment, checked,
//! given a route, and filtered and ranked for one account and working folder.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_proto::{McpRoute, McpServer, McpSource, McpTransport};
use cm_store::{McpDisabled, McpEnabled};
use url::Url;

use super::discovery::{Discovered, Scope};
use super::expand::expand;
use super::route;
use super::spec::{RemoteKind, Secret, Secrets, Spec, check_text};

const MAX_NAME: usize = 256;

/// How a usable server is run or reached, with its settings filled in.
#[derive(Debug, Clone)]
pub(crate) enum Plan {
    Run {
        command: String,
        args: Vec<String>,
        env: Secrets,
    },
    Remote {
        kind: RemoteKind,
        url: Url,
        headers: Secrets,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct Server {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) scope: Scope,
    pub(crate) view: McpTransport,
    pub(crate) route: McpRoute,
    pub(crate) problem: Option<String>,
    pub(crate) plan: Option<Plan>,
}

/// Where a session works: its folder, and the folder Claude Code keys its local scope by
/// (the repository's top folder, or the folder itself outside a repository).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Place<'a> {
    pub(crate) cwd: &'a Path,
    pub(crate) project: &'a Path,
}

#[derive(Debug, Default)]
pub(crate) struct Catalog {
    pub(crate) servers: Vec<Server>,
    disabled: HashSet<(String, InstanceId)>,
    /// Off-by-default servers turned on, by account.
    enabled: HashSet<(String, InstanceId)>,
    accounts: Vec<InstanceId>,
}

impl Catalog {
    /// Settings are filled in through `lookup`; manual servers are taken as they are.
    pub(crate) fn build(
        found: Vec<Discovered>,
        disabled: &[McpDisabled],
        enabled: &[McpEnabled],
        accounts: &[InstanceId],
        lookup: &impl Fn(&str) -> Option<String>,
    ) -> Self {
        Self {
            servers: found
                .into_iter()
                .map(|entry| resolve(entry, lookup))
                .collect(),
            disabled: disabled
                .iter()
                .map(|row| (row.server.clone(), row.instance))
                .collect(),
            enabled: enabled
                .iter()
                .map(|row| (row.server.clone(), row.instance))
                .collect(),
            accounts: accounts.to_vec(),
        }
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Server> {
        self.servers.iter().find(|server| server.id == id)
    }

    /// Control of this computer is on for every account, with no choice stored.
    pub(crate) fn is_enabled(&self, id: &str, instance: InstanceId) -> bool {
        if id == super::builtin::ID {
            return true;
        }
        let key = (id.to_owned(), instance);
        if self.is_off_by_default(id) {
            self.enabled.contains(&key)
        } else {
            !self.disabled.contains(&key)
        }
    }

    /// The other built-in servers are off until turned on, but for `cm-feedback`, which only
    /// sends reports to the Claude Manager team, and `cm-pages`, which publishes pages the
    /// person asked Claude for.
    fn is_off_by_default(&self, id: &str) -> bool {
        id != super::builtin_feedback::ID
            && id != super::builtin_pages::ID
            && self
                .get(id)
                .is_some_and(|server| server.scope == Scope::BuiltIn)
    }

    pub(crate) fn view(&self, server: &Server) -> McpServer {
        let mut disabled_for: Vec<InstanceId> = if server.scope == Scope::BuiltIn {
            self.accounts
                .iter()
                .copied()
                .filter(|instance| !self.is_enabled(&server.id, *instance))
                .collect()
        } else {
            self.disabled
                .iter()
                .filter(|(id, _)| *id == server.id)
                .map(|(_, instance)| *instance)
                .collect()
        };
        disabled_for.sort_unstable();
        McpServer {
            id: server.id.clone(),
            name: server.name.clone(),
            source: match &server.scope {
                Scope::User => McpSource::ClaudeUser,
                Scope::Local(path) | Scope::Project(path) => McpSource::ClaudeProject {
                    path: path.display().to_string(),
                },
                Scope::Manual => McpSource::Manual,
                Scope::BuiltIn => McpSource::BuiltIn,
            },
            transport: server.view.clone(),
            route: server.route,
            disabled_for,
            problem: server.problem.clone(),
            is_stale: false,
        }
    }

    /// Usable servers turned on for `instance` that apply at `place`, or, without a place,
    /// in any folder of `shared` (the account's shared folders). Same-named servers are all
    /// kept; see [`Catalog::effective`].
    pub(crate) fn offered<'a>(
        &'a self,
        instance: InstanceId,
        place: Option<Place<'_>>,
        shared: &[PathBuf],
    ) -> Vec<&'a Server> {
        self.servers
            .iter()
            .filter(|server| server.plan.is_some() && self.is_enabled(&server.id, instance))
            .filter(|server| applies(&server.scope, place, shared))
            .collect()
    }

    /// What a session at `place` gets: one server per name, Claude Code's local scope first,
    /// then the closest `.mcp.json`, then user scope, then the ones added in Claude Manager.
    pub(crate) fn effective<'a>(
        &'a self,
        instance: InstanceId,
        place: Place<'_>,
        shared: &[PathBuf],
    ) -> Vec<&'a Server> {
        choose(self.offered(instance, Some(place), shared))
    }

    /// Those turned off for `instance` that a session at `place` reaches without this computer,
    /// as long as Linux still has them registered.
    pub(crate) fn turned_off<'a>(
        &'a self,
        instance: InstanceId,
        place: Place<'_>,
        shared: &[PathBuf],
    ) -> impl Iterator<Item = &'a Server> {
        self.servers.iter().filter(move |server| {
            server.route == McpRoute::Direct
                && server.plan.is_some()
                && !self.is_enabled(&server.id, instance)
                && applies(&server.scope, Some(place), shared)
        })
    }

    pub(crate) fn globals(&self, instance: InstanceId) -> Vec<&Server> {
        choose(self.servers.iter().filter(|server| {
            matches!(server.scope, Scope::User | Scope::Manual | Scope::BuiltIn)
                && server.plan.is_some()
                && self.is_enabled(&server.id, instance)
        }))
    }
}

fn choose<'a>(servers: impl IntoIterator<Item = &'a Server>) -> Vec<&'a Server> {
    let mut chosen: HashMap<&str, &Server> = HashMap::new();
    for server in servers {
        let entry = chosen.entry(server.name.as_str()).or_insert(server);
        if rank(&server.scope) < rank(&entry.scope) {
            *entry = server;
        }
    }
    let mut servers: Vec<&Server> = chosen.into_values().collect();
    servers.sort_by(|first, second| first.name.cmp(&second.name));
    servers
}

fn rank(scope: &Scope) -> (u8, usize) {
    match scope {
        Scope::Local(_) => (0, 0),
        Scope::Project(path) => (1, usize::MAX - path.components().count()),
        Scope::User => (2, 0),
        Scope::Manual => (3, 0),
        Scope::BuiltIn => (4, 0),
    }
}

fn applies(scope: &Scope, place: Option<Place<'_>>, shared: &[PathBuf]) -> bool {
    match (scope, place) {
        (Scope::User | Scope::Manual | Scope::BuiltIn, _) => true,
        (Scope::Local(folder), Some(place)) => same_folder(place.project, folder),
        (Scope::Project(folder), Some(place)) => is_within(place.cwd, folder),
        (Scope::Local(folder) | Scope::Project(folder), None) => shared
            .iter()
            .any(|share| is_within(share, folder) || is_within(folder, share)),
    }
}

/// Whether `path` is `folder` or inside it, component by component (case-insensitively on
/// Windows, as its file systems compare names), with `\\?\` before either or not: shared
/// folders keep the one Windows resolved them with, paths Linux names come without.
pub(crate) fn is_within(path: &Path, folder: &Path) -> bool {
    let (path, folder) = (
        cm_platform::without_verbatim_prefix(path),
        cm_platform::without_verbatim_prefix(folder),
    );
    let mut path = path.components();
    folder
        .components()
        .all(|wanted| path.next().is_some_and(|part| same_component(part, wanted)))
}

pub(super) fn same_folder(first: &Path, second: &Path) -> bool {
    is_within(first, second) && is_within(second, first)
}

fn same_component(first: std::path::Component<'_>, second: std::path::Component<'_>) -> bool {
    if cfg!(windows) {
        first
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&second.as_os_str().to_string_lossy())
    } else {
        first == second
    }
}

fn resolve(entry: Discovered, lookup: &impl Fn(&str) -> Option<String>) -> Server {
    let Discovered {
        id,
        name,
        scope,
        spec,
        view,
    } = entry;
    let route = match &spec {
        Ok(Spec::Stdio { .. }) => McpRoute::ThisComputer,
        Ok(Spec::Remote { url, .. }) => Url::parse(url)
            .map(|url| route::classify(&url))
            .unwrap_or(McpRoute::Direct),
        Err(_) => match &view {
            McpTransport::Stdio { .. } => McpRoute::ThisComputer,
            McpTransport::Http { url, .. } | McpTransport::Sse { url, .. } => Url::parse(url)
                .map(|url| route::classify(&url))
                .unwrap_or(McpRoute::Direct),
        },
    };
    // Claude Manager's own entries are taken as they are, without `${…}`.
    let is_manual = matches!(scope, Scope::Manual | Scope::BuiltIn);
    let planned = spec.and_then(|spec| {
        if name.is_empty() || name.len() > MAX_NAME || name.chars().any(char::is_control) {
            return Err("its name cannot be used".to_owned());
        }
        plan(spec, is_manual, lookup)
    });
    let (plan, problem, route) = match planned {
        Ok(plan) => {
            let route = match &plan {
                Plan::Run { .. } => McpRoute::ThisComputer,
                Plan::Remote { url, .. } => route::classify(url),
            };
            (Some(plan), None, route)
        }
        Err(problem) => (None, Some(problem), route),
    };
    Server {
        id,
        name,
        scope,
        view,
        route,
        problem,
        plan,
    }
}

/// Fills in `${…}` (not for servers added in Claude Manager, whose values are literal) and
/// checks the URL.
fn plan(
    spec: Spec,
    is_literal: bool,
    lookup: &impl Fn(&str) -> Option<String>,
) -> Result<Plan, String> {
    let mut missing = Vec::new();
    let mut fill = |text: &str| {
        if is_literal {
            text.to_owned()
        } else {
            expand(text, lookup, &mut missing)
        }
    };
    let plan = match spec {
        Spec::Stdio { command, args, env } => {
            let command = fill(&command);
            check_text(&command, "command")?;
            if command.trim().is_empty() {
                return Err("its command is empty".into());
            }
            let args: Vec<String> = args.iter().map(|argument| fill(argument)).collect();
            for argument in &args {
                check_text(argument, "arguments")?;
            }
            let env: Secrets = env
                .iter()
                .map(|(name, value)| (name.clone(), Secret::new(fill(value.expose()))))
                .collect();
            for value in env.values() {
                check_text(value.expose(), "environment")?;
            }
            Plan::Run { command, args, env }
        }
        Spec::Remote { kind, url, headers } => {
            let url = fill(&url);
            check_text(&url, "url")?;
            let headers: Secrets = headers
                .iter()
                .map(|(name, value)| (name.clone(), Secret::new(fill(value.expose()))))
                .collect();
            for value in headers.values() {
                check_text(value.expose(), "headers")?;
                if value.expose().contains(['\r', '\n']) {
                    return Err("a header value has a line break".into());
                }
            }
            let url = Url::parse(&url).map_err(|_| "its url is not valid".to_owned())?;
            if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
                return Err("its url is not http or https".into());
            }
            Plan::Remote { kind, url, headers }
        }
    };
    match missing.as_slice() {
        [] => Ok(plan),
        names => Err(format!(
            "it uses {}, which this computer does not set",
            names
                .iter()
                .map(|name| format!("${{{name}}}"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::mcp::spec::rough_view;

    fn entry(id: &str, scope: Scope, value: serde_json::Value) -> Discovered {
        let name = id.rsplit(':').next().unwrap().to_owned();
        let spec = Spec::parse(&value);
        let view = spec
            .as_ref()
            .map_or_else(|_| rough_view(&value), Spec::view);
        Discovered {
            id: id.into(),
            name,
            scope,
            spec,
            view,
        }
    }

    fn lookup(name: &str) -> Option<String> {
        match name {
            "TOKEN" => Some("t0k3n".into()),
            "PORT" => Some("8090".into()),
            _ => None,
        }
    }

    fn catalog(disabled: &[McpDisabled]) -> Catalog {
        let project = PathBuf::from("/Users/me/repo");
        let found = vec![
            entry(
                "user:chrome",
                Scope::User,
                json!({"command": "npx", "args": ["chrome-devtools-mcp"]}),
            ),
            entry(
                "user:unity",
                Scope::User,
                json!({"type": "http", "url": "http://localhost:${PORT}/mcp"}),
            ),
            entry(
                "user:remote",
                Scope::User,
                json!({"type": "http", "url": "https://mcp.example.com/mcp", "headers": {"Authorization": "Bearer ${TOKEN}"}}),
            ),
            entry(
                "user:missing",
                Scope::User,
                json!({"command": "x", "env": {"KEY": "${NOT_SET}"}}),
            ),
            entry(
                "user:ws",
                Scope::User,
                json!({"type": "ws", "url": "ws://localhost:1"}),
            ),
            entry(
                "local:/Users/me/repo:chrome",
                Scope::Local(project.clone()),
                json!({"command": "/opt/chrome-mcp"}),
            ),
            entry(
                "project:/Users/me/repo:figma",
                Scope::Project(project.clone()),
                json!({"type": "sse", "url": "http://127.0.0.1:3845/sse"}),
            ),
            entry(
                "project:/Users/me/repo/app:figma",
                Scope::Project(project.join("app")),
                json!({"type": "sse", "url": "http://127.0.0.1:3846/sse"}),
            ),
            entry(
                "manual:unity",
                Scope::Manual,
                json!({"command": "unity-mcp", "env": {"A": "${TOKEN}"}}),
            ),
        ];
        Catalog::build(found, disabled, &[], &[], &lookup)
    }

    fn ids(servers: &[&Server]) -> Vec<String> {
        servers.iter().map(|server| server.id.clone()).collect()
    }

    #[test]
    fn fills_in_checks_and_routes_every_server() {
        let catalog = catalog(&[]);
        let get = |id: &str| catalog.get(id).unwrap();
        assert_eq!(get("user:chrome").route, McpRoute::ThisComputer);
        assert_eq!(get("user:unity").route, McpRoute::Forwarded);
        let Some(Plan::Remote { url, .. }) = &get("user:unity").plan else {
            panic!("expected a remote plan");
        };
        assert_eq!(url.as_str(), "http://localhost:8090/mcp");
        assert_eq!(get("user:remote").route, McpRoute::Direct);
        let Some(Plan::Remote { headers, .. }) = &get("user:remote").plan else {
            panic!("expected a remote plan");
        };
        assert_eq!(headers["Authorization"].expose(), "Bearer t0k3n");
        assert_eq!(
            get("user:missing").problem.as_deref(),
            Some("it uses ${NOT_SET}, which this computer does not set")
        );
        assert!(get("user:ws").problem.is_some());
        // Values typed into Claude Manager are taken literally.
        let Some(Plan::Run { env, .. }) = &get("manual:unity").plan else {
            panic!("expected a program");
        };
        assert_eq!(env["A"].expose(), "${TOKEN}");
    }

    #[test]
    fn expanded_settings_obey_the_same_limits_as_literal_settings() {
        let lookup = |name: &str| match name {
            "EMPTY" => Some(String::new()),
            "NUL" => Some("x\0y".into()),
            "LONG" => Some("x".repeat(super::super::spec::MAX_TEXT + 1)),
            "LINES" => Some("first\r\nInjected: second".into()),
            _ => None,
        };
        for value in [
            json!({"command": "${EMPTY}"}),
            json!({"command": "x", "args": ["${NUL}"]}),
            json!({"command": "x", "env": {"KEY": "${LONG}"}}),
            json!({"type": "http", "url": "https://example.com/${NUL}"}),
            json!({"type": "http", "url": "https://example.com", "headers": {"X-Key": "${LINES}"}}),
        ] {
            let catalog = Catalog::build(
                vec![entry("user:test", Scope::User, value)],
                &[],
                &[],
                &[],
                &lookup,
            );
            let server = catalog.get("user:test").unwrap();
            assert!(server.plan.is_none());
            assert!(server.problem.is_some());
        }
    }

    #[test]
    fn views_carry_names_but_never_values() {
        let catalog = catalog(&[]);
        let view = catalog.view(catalog.get("user:remote").unwrap());
        assert_eq!(
            view.transport,
            McpTransport::Http {
                url: "https://mcp.example.com/mcp".into(),
                header_names: vec!["Authorization".into()],
            }
        );
        let text = serde_json::to_string(&view).unwrap();
        assert!(!text.contains("t0k3n"), "{text}");
        assert_eq!(
            catalog
                .view(catalog.get("project:/Users/me/repo:figma").unwrap())
                .source,
            McpSource::ClaudeProject {
                path: "/Users/me/repo".into()
            }
        );
    }

    #[test]
    fn sessions_get_one_server_per_name_by_scope() {
        let catalog = catalog(&[]);
        let instance = InstanceId::generate();
        let shared = vec![PathBuf::from("/Users/me/repo")];
        let app = Path::new("/Users/me/repo/app/src");
        let repo = Path::new("/Users/me/repo");
        let place = Place {
            cwd: app,
            project: repo,
        };
        assert_eq!(
            ids(&catalog.effective(instance, place, &shared)),
            [
                "local:/Users/me/repo:chrome",
                "project:/Users/me/repo/app:figma",
                "user:remote",
                "user:unity",
            ]
        );
        // Outside the repository only the servers for every folder remain.
        let elsewhere = Place {
            cwd: Path::new("/Users/me/other"),
            project: Path::new("/Users/me/other"),
        };
        assert_eq!(
            ids(&catalog.effective(instance, elsewhere, &shared)),
            ["user:chrome", "user:remote", "user:unity"]
        );
    }

    #[test]
    fn turned_off_servers_make_way_for_the_next_one_only_for_that_account() {
        let instance = InstanceId::generate();
        let other = InstanceId::generate();
        let catalog = catalog(&[McpDisabled {
            server: "local:/Users/me/repo:chrome".into(),
            instance,
        }]);
        let shared = vec![PathBuf::from("/Users/me/repo")];
        let place = Place {
            cwd: Path::new("/Users/me/repo"),
            project: Path::new("/Users/me/repo"),
        };
        let chrome = |account| {
            catalog
                .effective(account, place, &shared)
                .into_iter()
                .find(|server| server.name == "chrome")
                .map(|server| server.id.clone())
        };
        assert_eq!(chrome(instance).as_deref(), Some("user:chrome"));
        assert_eq!(
            chrome(other).as_deref(),
            Some("local:/Users/me/repo:chrome")
        );
        assert_eq!(
            catalog
                .view(catalog.get("local:/Users/me/repo:chrome").unwrap())
                .disabled_for,
            [instance]
        );
    }

    #[test]
    fn without_a_folder_project_servers_need_a_related_shared_folder() {
        let catalog = catalog(&[]);
        let instance = InstanceId::generate();
        let inside = vec![PathBuf::from("/Users/me/repo/app")];
        let unrelated = vec![PathBuf::from("/Users/me/notes")];
        let offered = |shared: &[PathBuf]| ids(&catalog.offered(instance, None, shared));
        assert!(offered(&inside).contains(&"project:/Users/me/repo:figma".to_owned()));
        assert!(offered(&inside).contains(&"local:/Users/me/repo:chrome".to_owned()));
        assert!(
            !offered(&unrelated)
                .iter()
                .any(|id| id.starts_with("project:") || id.starts_with("local:"))
        );
    }

    #[test]
    fn folders_compare_by_whole_components() {
        assert!(is_within(Path::new("/a/b/c"), Path::new("/a/b")));
        assert!(is_within(Path::new("/a/b"), Path::new("/a/b")));
        assert!(!is_within(Path::new("/a/bc"), Path::new("/a/b")));
        assert!(!is_within(Path::new("/a"), Path::new("/a/b")));
    }

    #[test]
    fn a_folder_windows_resolved_is_the_one_linux_names_without_its_prefix() {
        assert!(is_within(Path::new(r"D:\work"), Path::new(r"\\?\D:\work")));
        assert!(is_within(Path::new(r"\\?\D:\work"), Path::new(r"D:\work")));
        assert!(same_folder(Path::new(r"\\?\D:\"), Path::new(r"D:\")));
        assert!(!is_within(
            Path::new(r"\\server\share\work"),
            Path::new(r"\\?\UNC\server\share\work")
        ));
    }

    #[test]
    fn the_host_server_is_on_for_every_account_whatever_was_stored() {
        let first = InstanceId::generate();
        let second = InstanceId::generate();
        let id = super::super::builtin::ID;
        let found = vec![super::super::builtin::discovered(Path::new(
            "/Applications/Claude Manager.app/Contents/MacOS/cm-hostctl",
        ))];
        // Choices from before every account had it change nothing.
        let disabled = [McpDisabled {
            server: id.into(),
            instance: first,
        }];
        let catalog = Catalog::build(found, &disabled, &[], &[first, second], &|_: &str| None);
        assert!(catalog.is_enabled(id, first));
        assert!(catalog.is_enabled(id, second));
        let server = catalog.get(id).unwrap();
        assert_eq!(server.route, McpRoute::ThisComputer);
        assert!(server.problem.is_none());
        let view = catalog.view(server);
        assert_eq!(view.source, McpSource::BuiltIn);
        assert!(view.disabled_for.is_empty());
        assert_eq!(ids(&catalog.globals(first)), [id]);
        assert_eq!(ids(&catalog.globals(second)), [id]);
    }

    #[test]
    fn the_feedback_server_is_on_until_turned_off_for_an_account() {
        let on = InstanceId::generate();
        let off = InstanceId::generate();
        let id = super::super::builtin_feedback::ID;
        let disabled = [McpDisabled {
            server: id.into(),
            instance: off,
        }];
        let catalog = Catalog::build(
            vec![super::super::builtin_feedback::discovered()],
            &disabled,
            &[],
            &[on, off],
            &|_: &str| None,
        );
        assert!(catalog.is_enabled(id, on));
        assert!(!catalog.is_enabled(id, off));
        let server = catalog.get(id).unwrap();
        assert!(server.problem.is_none());
        assert_eq!(server.route, McpRoute::ThisComputer);
        let view = catalog.view(server);
        assert_eq!(view.source, McpSource::BuiltIn);
        assert_eq!(view.disabled_for, [off]);
        assert_eq!(ids(&catalog.globals(on)), [id]);
        assert!(catalog.globals(off).is_empty());
        let entries = super::super::config::entries(&catalog.globals(on), &Default::default());
        assert_eq!(
            entries["cm-feedback"],
            serde_json::json!({
                "type": "stdio",
                "command": cm_instance::MCP_BRIDGE,
                "args": ["connect", id],
            })
        );
    }
}
