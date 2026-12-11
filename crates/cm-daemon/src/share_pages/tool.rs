//! The built-in MCP server `cm-pages`, answered by the daemon over the connection an account's
//! hub handed over. The caller is the hub's account.

use std::sync::Arc;

use async_trait::async_trait;
use cm_model::InstanceId;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::SharePages;
use super::messages::shown;
use super::rules::{
    MAX_EXPIRY_HOURS, MAX_FILE_BYTES, MAX_FILES, MAX_INLINE_HTML, MAX_PAGE_BYTES, MAX_TITLE,
};
use crate::mcp::builtin_rpc::{self, Settings};
use crate::mcp::{GuestPipe, Launcher};

pub(crate) const SERVER_ID: &str = "builtin:pages";
/// The name Claude Code knows it by: its tools are `mcp__cm-pages__…`.
pub(crate) const SERVER_NAME: &str = "cm-pages";
pub(crate) const ALLOW_RULE: &str = "mcp__cm-pages";

const PUBLISH: &str = "publish_page";
const UPDATE: &str = "update_page";
const LIST: &str = "list_pages";
const ENABLE: &str = "set_page_enabled";
const DELETE: &str = "delete_page";

const INSTRUCTIONS: &str = "Publishes static web pages (an HTML file, or a folder with \
    index.html and its assets) from this Linux at a public link anyone with the link can open, \
    and manages the pages published before. Use it when the user wants a shareable page, demo, \
    report or prototype link.";

const SETTINGS: Settings = Settings {
    name: SERVER_NAME,
    instructions: INSTRUCTIONS,
    // A 512 KiB page given inline, with room for JSON's escapes.
    max_line: 1024 * 1024,
    max_calls: 2,
    busy: "two calls are running already; wait for one to finish",
};

/// Who connected, and through what.
pub(crate) struct Caller {
    pub(crate) pages: Arc<SharePages>,
    pub(crate) instance: InstanceId,
    /// The session's working folder in Linux, for relative paths.
    pub(crate) cwd: String,
    pub(crate) launcher: Arc<dyn Launcher>,
    pub(crate) pipe: GuestPipe,
    pub(crate) cancel: CancellationToken,
}

/// Serves one connection until it ends.
pub(crate) async fn serve(caller: Caller) {
    let Caller {
        pages,
        instance,
        cwd,
        launcher,
        pipe,
        cancel,
    } = caller;
    tracing::debug!(%instance, "share pages MCP connection opened");
    let session = Arc::new(Session {
        pages,
        instance,
        cwd,
        launcher,
    });
    builtin_rpc::serve(&SETTINGS, session, pipe, cancel).await;
    tracing::debug!(%instance, "share pages MCP connection closed");
}

pub(crate) struct Session {
    pub(crate) pages: Arc<SharePages>,
    pub(crate) instance: InstanceId,
    pub(crate) cwd: String,
    pub(crate) launcher: Arc<dyn Launcher>,
}

#[async_trait]
impl builtin_rpc::Tools for Session {
    fn definitions(&self) -> Value {
        definitions()
    }

    async fn call(&self, name: String, arguments: Value, _: builtin_rpc::Progress) -> Value {
        let pages = &self.pages;
        let (instance, cwd, launcher) = (self.instance, &self.cwd, self.launcher.as_ref());
        let outcome = match name.as_str() {
            PUBLISH => pages.publish(instance, cwd, launcher, arguments).await,
            UPDATE => pages.update(instance, cwd, launcher, arguments).await,
            LIST => match super::request::nothing(arguments) {
                Ok(()) => pages.list_for(instance).await,
                Err(error) => Err(error),
            },
            ENABLE => pages.enable_for(instance, arguments).await,
            DELETE => pages.delete_for(instance, arguments).await,
            _ => Err(format!(
                "there is no tool named {}; the tools are {PUBLISH}, {UPDATE}, {LIST}, {ENABLE} and {DELETE}",
                shown(&name)
            )),
        };
        builtin_rpc::answer(outcome)
    }
}

fn expiry_properties(properties: &mut serde_json::Map<String, Value>) {
    properties.insert(
        "expires_in_hours".into(),
        json!({
            "type": "number",
            "exclusiveMinimum": 0,
            "maximum": MAX_EXPIRY_HOURS,
            "description": "Only when the user asked for the link to stop working after a while: hours from now, such as 24 or 168."
        }),
    );
    properties.insert(
        "expires_at".into(),
        json!({
            "type": "string",
            "description": "Only when the user asked for the link to stop working at a certain time: RFC 3339 with its zone, such as 2026-12-01T18:00:00+08:00."
        }),
    );
}

fn content_properties(properties: &mut serde_json::Map<String, Value>) {
    properties.insert(
        "path".into(),
        json!({
            "type": "string",
            "description": "A path in this Linux (absolute, or relative to your working folder; ~ is not expanded): an .html file, published as the page, or the page's own folder with index.html at its top, such as a build's output folder, published with every file in it. Never a project's root or a home folder. Entries inside it whose names start with a dot are left out; links are refused."
        }),
    );
    properties.insert(
        "html".into(),
        json!({
            "type": "string",
            "maxLength": MAX_INLINE_HTML,
            "description": "Instead of path: the whole page as one HTML document, with its CSS and scripts inline."
        }),
    );
}

fn page_property() -> Value {
    json!({
        "type": "string",
        "description": "The page's id, link (such as https://cmc.moe/k3v9q2m7x1ab) or 12-character slug, from publish_page or list_pages."
    })
}

pub(crate) fn definitions() -> Value {
    let rules = format!(
        "A page is static files only: at most {MAX_FILES} files, {} MB in all and {} MB each, of these types: {}. \
Every part of a path starts with a letter or digit and holds only letters, digits, '.', '_' and '-' (no spaces). Text files must be UTF-8.",
        MAX_PAGE_BYTES / (1024 * 1024),
        MAX_FILE_BYTES / (1024 * 1024),
        super::rules::allowed_types(),
    );
    let publish = format!(
        "Publishes a static web page from this Linux at a public link, such as https://cmc.moe/k3v9q2m7x1ab, and answers the link. \
Use it when the user wants a shareable link to a web page, demo, report, prototype or visualization, to open in a browser or send to others.\n\n\
Anyone who has the link can open the page, without signing in. Never put passwords, tokens, keys, private conversations or personal data in a page.\n\n\
The page runs in a sandbox: scripts may load only the page's own files and files from cdnjs.cloudflare.com, cdn.jsdelivr.net and unpkg.com, stylesheets and fonts also from Google Fonts, and nothing can be sent to any other site (no fetch to APIs, no forms, no tracking). \
Cookies, localStorage, alert/confirm/prompt dialogs and file downloads do not work there either, so keep state in memory and show messages in the page. \
So bundle the data the page needs into its files, and use relative links between its files. {rules}\n\n\
Give path (an .html file, or the page's own folder with index.html at its top, such as a build's output folder) or html (a whole document). \
Every file in the folder is published, so give only the folder that holds the page and its assets, never a project's root or a home folder. \
The link never expires unless the user asked for that; only then give expires_in_hours or expires_at. \
After publishing, give the user the link. To change a page later, use update_page: its link stays the same."
    );
    let mut publish_properties = serde_json::Map::new();
    publish_properties.insert(
        "title".into(),
        json!({
            "type": "string",
            "minLength": 1,
            "maxLength": MAX_TITLE,
            "description": "What the page is, in the user's language; the user sees it in Claude Manager's list of their pages."
        }),
    );
    content_properties(&mut publish_properties);
    expiry_properties(&mut publish_properties);

    let mut update_properties = serde_json::Map::new();
    update_properties.insert("page".into(), page_property());
    update_properties.insert(
        "title".into(),
        json!({"type": "string", "minLength": 1, "maxLength": MAX_TITLE, "description": "A new title."}),
    );
    content_properties(&mut update_properties);
    expiry_properties(&mut update_properties);
    update_properties.insert(
        "never_expires".into(),
        json!({"type": "boolean", "description": "true: the link stops expiring."}),
    );

    json!([
        {
            "name": PUBLISH,
            "description": publish,
            "inputSchema": {
                "type": "object",
                "properties": publish_properties,
                "required": ["title"],
                "additionalProperties": false
            }
        },
        {
            "name": UPDATE,
            "description": format!(
                "Changes a page published before, keeping its link: its title, its expiry, or its content (path or html, as for publish_page; every file is replaced). \
    Change the content only when the user asked for the page to change, and the expiry only when the user asked. \
    A path is the page's own folder (such as a build's output folder), never a project's root or a home folder. \
    Never put secrets or personal data in a page. {rules}"
            ),
            "inputSchema": {
                "type": "object",
                "properties": update_properties,
                "required": ["page"],
                "additionalProperties": false
            }
        },
        {
            "name": LIST,
            "description": "Lists the user's published pages (from every account, newest change first) with their links, status (active, disabled or expired), expiry and size, and how much of their allowance they take.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": ENABLE,
            "description": "Turns a page's link off, so visitors see that the page was turned off (the page is kept), or back on. Use it when the user asks to stop or resume sharing a page.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "page": page_property(),
                    "enabled": {"type": "boolean", "description": "false turns the link off, true turns it on."}
                },
                "required": ["page", "enabled"],
                "additionalProperties": false
            }
        },
        {
            "name": DELETE,
            "description": "Deletes a page and its files; its link stops working for good. Only when the user asked to delete that page: this cannot be undone.",
            "inputSchema": {
                "type": "object",
                "properties": {"page": page_property()},
                "required": ["page"],
                "additionalProperties": false
            }
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_say_when_and_how_to_use_them() {
        let tools = definitions();
        let names: Vec<&str> = tools
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, [PUBLISH, UPDATE, LIST, ENABLE, DELETE]);
        let publish = tools[0]["description"].as_str().unwrap();
        for words in [
            "shareable",
            "Anyone who has the link can open the page",
            "Never put passwords",
            "cdnjs.cloudflare.com, cdn.jsdelivr.net and unpkg.com",
            "nothing can be sent to any other site",
            "bundle the data",
            "never expires unless the user asked",
            "give the user the link",
            "at most 200 files, 20 MB in all and 10 MB each",
        ] {
            assert!(publish.contains(words), "{words}");
        }
        for words in [
            "give only the folder that holds the page",
            "never a project's root",
        ] {
            assert!(publish.contains(words), "{words}");
        }
        let path = tools[0]["inputSchema"]["properties"]["path"]["description"]
            .as_str()
            .unwrap();
        assert!(path.contains("Never a project's root"), "{path}");
        let update = tools[1]["description"].as_str().unwrap();
        for words in [
            "Change the content only when the user asked",
            "the expiry only when the user asked",
            "never a project's root",
        ] {
            assert!(update.contains(words), "{words}");
        }
        assert!(
            tools[4]["description"]
                .as_str()
                .unwrap()
                .contains("Only when the user asked")
        );
        for tool in tools.as_array().unwrap() {
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        }
        assert_eq!(tools[0]["inputSchema"]["required"], json!(["title"]));
        assert_eq!(
            tools[0]["inputSchema"]["properties"]["html"]["maxLength"],
            512 * 1024
        );
        assert!(tools[1]["inputSchema"]["properties"]["never_expires"].is_object());
        assert!(tools[0]["inputSchema"]["properties"]["never_expires"].is_null());
    }
}
