//! The MCP tools: descriptions and schemas, argument checks, and what each one does.

mod apps;
mod builds;
#[cfg(all(test, unix))]
mod detached_builds_tests;
mod input;
mod position;
mod queue;
mod render;
mod screen;
mod shell;
mod status;
mod targets;
mod ui;

use std::io;

use base64::Engine;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::context::Context;
use crate::imaging::ImagingError;
use crate::platform::{DesktopGone, PlatformError};
use crate::shell::JobError;

pub(crate) enum Content {
    Text(String),
    Image { data: Vec<u8>, mime: &'static str },
}

pub(crate) type ToolResult = Result<Vec<Content>, ToolError>;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ToolError {
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Platform(#[from] PlatformError),
    #[error(transparent)]
    Gone(#[from] DesktopGone),
    #[error(transparent)]
    Job(#[from] JobError),
    #[error(transparent)]
    Imaging(#[from] ImagingError),
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Lease(#[from] crate::lease::LeaseError),
    /// Every build slot stayed taken; says by whom and what to do instead.
    #[error("{0}")]
    Busy(String),
    #[error(transparent)]
    Slots(#[from] crate::build_slots::SlotError),
}

pub(crate) struct Tool {
    pub(crate) name: &'static str,
    pub(crate) description: &'static str,
    pub(crate) schema: fn() -> Value,
}

fn all() -> impl Iterator<Item = &'static Tool> {
    shell::TOOLS
        .iter()
        .chain(screen::TOOLS)
        .chain(ui::TOOLS)
        .chain(input::TOOLS)
        .chain(apps::TOOLS)
        .chain(status::TOOLS)
        .chain(queue::TOOLS)
}

/// The `tools/list` answer.
pub(crate) fn definitions() -> Vec<Value> {
    all()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "inputSchema": (tool.schema)(),
            })
        })
        .collect()
}

/// Runs a tool and returns the `tools/call` result; failures are results too, so Claude reads
/// them.
pub(crate) async fn call(name: &str, arguments: Value, context: &Context) -> Value {
    let outcome = match dispatch(name, arguments, context).await {
        Some(outcome) => outcome,
        None => Err(ToolError::Invalid(format!("no tool named `{name}`"))),
    };
    match outcome {
        Ok(content) => json!({ "content": encode(content), "isError": false }),
        Err(error) => {
            tracing::debug!(tool = name, %error, "tool failed");
            json!({
                "content": [{ "type": "text", "text": error.to_string() }],
                "isError": true,
            })
        }
    }
}

/// Tools that move the pointer, type, bring an app forward or replace the clipboard: one
/// connection at a time across every account (`crate::lease`).
const TAKES_INPUT: &[&str] = &[
    "click",
    "hover",
    "drag",
    "scroll",
    "type",
    "key",
    "clipboard",
    "app_launch",
    "app_activate",
];

async fn dispatch(name: &str, arguments: Value, context: &Context) -> Option<ToolResult> {
    let Some(lease) = context
        .input_lease
        .as_ref()
        .filter(|_| TAKES_INPUT.contains(&name))
    else {
        return route(name, arguments, context).await;
    };
    match lease.hold(route(name, arguments, context)).await {
        Ok(outcome) => outcome,
        Err(error) => Some(Err(error.into())),
    }
}

async fn route(name: &str, arguments: Value, context: &Context) -> Option<ToolResult> {
    if let Some(outcome) = shell::call(name, &arguments, context).await {
        return Some(outcome);
    }
    if let Some(outcome) = queue::call(name, &arguments, context).await {
        return Some(outcome);
    }
    if let Some(outcome) = screen::call(name, &arguments, context).await {
        return Some(outcome);
    }
    if let Some(outcome) = ui::call(name, &arguments, context).await {
        return Some(outcome);
    }
    if let Some(outcome) = input::call(name, &arguments, context).await {
        return Some(outcome);
    }
    if let Some(outcome) = apps::call(name, &arguments, context).await {
        return Some(outcome);
    }
    status::call(name, &arguments, context).await
}

fn encode(content: Vec<Content>) -> Vec<Value> {
    content
        .into_iter()
        .map(|item| match item {
            Content::Text(text) => json!({ "type": "text", "text": text }),
            Content::Image { data, mime } => json!({
                "type": "image",
                "data": base64::engine::general_purpose::STANDARD.encode(data),
                "mimeType": mime,
            }),
        })
        .collect()
}

/// The arguments as `T`; a missing argument object counts as empty.
pub(crate) fn parse<T: DeserializeOwned>(arguments: &Value) -> Result<T, ToolError> {
    let arguments = match arguments {
        Value::Null => Value::Object(Map::new()),
        other => other.clone(),
    };
    serde_json::from_value(arguments)
        .map_err(|error| ToolError::Invalid(format!("invalid arguments: {error}")))
}

/// A JSON Schema object with these properties, no others.
pub(crate) fn object(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

pub(crate) fn text(text: impl Into<String>) -> ToolResult {
    Ok(vec![Content::Text(text.into())])
}

/// `value`, or an error naming `field` and the allowed range.
pub(crate) fn within<T: PartialOrd + std::fmt::Display + Copy>(
    field: &str,
    value: T,
    low: T,
    high: T,
) -> Result<T, ToolError> {
    if value < low || value > high {
        return Err(ToolError::Invalid(format!(
            "{field} must be between {low} and {high}"
        )));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_tool_has_a_unique_name_and_an_object_schema() {
        let mut names = HashSet::new();
        for tool in all() {
            assert!(names.insert(tool.name), "duplicate tool {}", tool.name);
            assert!(!tool.description.is_empty());
            let schema = (tool.schema)();
            assert_eq!(schema["type"], "object", "{}", tool.name);
            assert_eq!(schema["additionalProperties"], false, "{}", tool.name);
            for required in schema["required"].as_array().unwrap() {
                assert!(
                    schema["properties"]
                        .get(required.as_str().unwrap())
                        .is_some(),
                    "{} requires an unknown property",
                    tool.name
                );
            }
        }
        assert!(names.len() >= 20);
    }

    #[test]
    fn reports_bad_arguments_clearly() {
        #[derive(serde::Deserialize, Debug)]
        #[serde(deny_unknown_fields)]
        struct Arguments {
            #[allow(dead_code)]
            text: String,
        }
        let error = parse::<Arguments>(&json!({ "txt": "x" })).unwrap_err();
        assert!(error.to_string().starts_with("invalid arguments"));
        assert!(within("count", 4, 1, 3).is_err());
        assert_eq!(within("count", 2, 1, 3).unwrap(), 2);
    }
}
