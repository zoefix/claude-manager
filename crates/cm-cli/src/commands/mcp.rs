//! `cm mcp`: host MCP servers and account-owned servers discovered in Linux.

use std::collections::BTreeMap;

use cm_proto::method;
use cm_proto::{
    ApiError, McpRoute, McpServer, McpServerTarget, McpSource, McpTransport, NewMcpServer,
    NewMcpTransport, SetMcpEnabled,
};
use secrecy::ExposeSecret;

use crate::app::{App, Failure};
use crate::cli::{McpChoice, McpCommand};
use crate::i18n::Texts;
use crate::output::{BOLD, DIM, WARN, home_relative};
use crate::terminal::read_secret;

pub(crate) async fn run(app: &mut App, command: McpCommand) -> Result<i32, Failure> {
    match command {
        McpCommand::List { json } => list(app, json).await,
        McpCommand::Enable(choice) => set_enabled(app, choice, true).await,
        McpCommand::Disable(choice) => set_enabled(app, choice, false).await,
        McpCommand::Add {
            name,
            url,
            sse,
            headers,
            env,
            command,
        } => add(app, name, url, sse, headers, env, command).await,
        McpCommand::Remove { server } => remove(app, &server).await,
        McpCommand::Stop => stop(app).await,
    }
}

async fn list(app: &mut App, json: bool) -> Result<i32, Failure> {
    let servers = app.call::<method::McpList>(()).await?.servers;
    if json {
        let text = serde_json::to_string_pretty(&servers)
            .map_err(|error| Failure::Api(ApiError::internal(error.to_string())))?;
        println!("{text}");
        return Ok(0);
    }
    let texts = app.texts();
    if servers.is_empty() {
        println!("{}", texts.get("mcp.none"));
        return Ok(0);
    }
    let instances = app.call::<method::InstanceList>(()).await?;
    let command_of = |id: &cm_model::InstanceId| {
        instances
            .iter()
            .find(|view| view.instance.id == *id)
            .map_or_else(|| id.to_string(), |view| view.instance.command())
    };
    for server in &servers {
        anstream::println!("{BOLD}{}{BOLD:#}  {DIM}{}{DIM:#}", server.name, server.id);
        anstream::println!(
            "    {} · {} · {}",
            route(texts, server.route),
            source(texts, &server.source, &command_of),
            transport(&server.transport)
        );
        if !server.disabled_for.is_empty() {
            let accounts: Vec<String> = server.disabled_for.iter().map(command_of).collect();
            anstream::println!(
                "    {}",
                texts.format("mcp.disabled_for", &[("accounts", &accounts.join(", "))])
            );
        }
        if let Some(problem) = &server.problem {
            anstream::println!(
                "    {WARN}{}{WARN:#}",
                texts.format("mcp.problem", &[("problem", problem)])
            );
        }
    }
    let command = app.manager_command().await;
    anstream::println!(
        "\n{DIM}{}{DIM:#}",
        app.texts().format("mcp.hint", &[("command", &command)])
    );
    Ok(0)
}

fn route(texts: Texts, route: McpRoute) -> String {
    let key = match route {
        McpRoute::ThisComputer => "mcp.route.this_computer",
        McpRoute::Forwarded => "mcp.route.forwarded",
        McpRoute::Direct => "mcp.route.direct",
        McpRoute::InVm => "mcp.route.in_vm",
    };
    texts.get(key).to_owned()
}

fn source(
    texts: Texts,
    source: &McpSource,
    command_of: &impl Fn(&cm_model::InstanceId) -> String,
) -> String {
    match source {
        McpSource::ClaudeUser => texts.get("mcp.source.user").to_owned(),
        McpSource::ClaudeProject { path } => {
            texts.format("mcp.source.project", &[("path", &home_relative(path))])
        }
        McpSource::Manual => texts.get("mcp.source.manual").to_owned(),
        McpSource::BuiltIn => texts.get("mcp.source.builtin").to_owned(),
        McpSource::Vm { instance, path, .. } => {
            let account = command_of(instance);
            let source = texts.format("mcp.source.vm", &[("account", &account)]);
            path.as_ref()
                .map_or(source.clone(), |path| format!("{source}, {path}"))
        }
    }
}

fn transport(transport: &McpTransport) -> String {
    match transport {
        McpTransport::Stdio { command, args, .. } => std::iter::once(command)
            .chain(args)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" "),
        McpTransport::Http { url, .. } => url.clone(),
        McpTransport::Sse { url, .. } => format!("{url} (SSE)"),
    }
}

/// The id of the server `reference` names: an id as it is, or a name only one server has.
async fn find(app: &mut App, reference: &str) -> Result<McpServer, Failure> {
    let servers = app.call::<method::McpList>(()).await?.servers;
    if let Some(server) = servers.iter().find(|server| server.id == reference) {
        return Ok(server.clone());
    }
    let named: Vec<&McpServer> = servers
        .iter()
        .filter(|server| server.name == reference)
        .collect();
    match named.as_slice() {
        [server] => Ok((*server).clone()),
        [] => Err(Failure::Api(ApiError::not_found("MCP server", reference))),
        several => {
            let ids: Vec<&str> = several.iter().map(|server| server.id.as_str()).collect();
            Err(Failure::Message(app.texts().format(
                "mcp.ambiguous",
                &[("name", &reference), ("ids", &ids.join(", "))],
            )))
        }
    }
}

async fn set_enabled(app: &mut App, choice: McpChoice, enabled: bool) -> Result<i32, Failure> {
    let server = find(app, &choice.server).await?;
    app.call::<method::McpSetEnabled>(SetMcpEnabled {
        server: server.id,
        instance: choice.account.clone(),
        enabled,
    })
    .await?;
    let key = if enabled {
        "mcp.enabled"
    } else {
        "mcp.disabled"
    };
    println!(
        "{}",
        app.texts().format(
            key,
            &[("server", &server.name), ("account", &choice.account)]
        )
    );
    Ok(0)
}

async fn add(
    app: &mut App,
    name: String,
    url: Option<String>,
    is_sse: bool,
    headers: Vec<String>,
    env: Vec<String>,
    command: Vec<String>,
) -> Result<i32, Failure> {
    if url.is_none() && (is_sse || !headers.is_empty()) {
        return Err(Failure::Message(app.texts().get("mcp.url_options").into()));
    }
    let transport = match (url, command.split_first()) {
        (Some(url), _) => {
            let headers = values(app, &headers, ':').await?;
            if is_sse {
                NewMcpTransport::Sse { url, headers }
            } else {
                NewMcpTransport::Http { url, headers }
            }
        }
        (None, Some((program, args))) => NewMcpTransport::Stdio {
            command: program.clone(),
            args: args.to_vec(),
            env: values(app, &env, '=').await?,
        },
        (None, None) => {
            return Err(Failure::Message(
                app.texts().get("mcp.needs_command").into(),
            ));
        }
    };
    let server = app
        .call::<method::McpAdd>(NewMcpServer { name, transport })
        .await?;
    println!(
        "{}",
        app.texts().format("mcp.added", &[("name", &server.name)])
    );
    Ok(0)
}

/// `NAME<separator>value` pairs; a bare name asks for its value without showing it.
async fn values(
    app: &App,
    items: &[String],
    separator: char,
) -> Result<BTreeMap<String, String>, Failure> {
    let mut values = BTreeMap::new();
    for item in items {
        let (name, value) = match item.split_once(separator) {
            Some((name, value)) => (name.trim().to_owned(), value.trim_start().to_owned()),
            None => {
                let name = item.trim().to_owned();
                let question = app.texts().format("mcp.value_prompt", &[("name", &name)]);
                let secret = read_secret(question)
                    .await
                    .map_err(|error| Failure::Message(error.to_string()))?
                    .ok_or(Failure::Exit(130))?;
                (name, secret.expose_secret().to_owned())
            }
        };
        values.insert(name, value);
    }
    Ok(values)
}

async fn remove(app: &mut App, reference: &str) -> Result<i32, Failure> {
    let server = find(app, reference).await?;
    app.call::<method::McpRemove>(McpServerTarget {
        server: server.id.clone(),
    })
    .await?;
    println!(
        "{}",
        app.texts().format("mcp.removed", &[("name", &server.name)])
    );
    Ok(0)
}

async fn stop(app: &mut App) -> Result<i32, Failure> {
    app.call::<method::HostStop>(()).await?;
    println!("{}", app.texts().get("mcp.stopped"));
    Ok(0)
}
