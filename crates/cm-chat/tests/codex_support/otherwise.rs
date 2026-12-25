//! What the server's own history has otherwise than it was heard, in words: without ids and
//! times, as a recording made anew has others.

use std::collections::BTreeSet;

use serde_json::Value;

/// A line for the turns it has, if they are not those heard, and one for each that says something
/// else, with the names of the fields.
pub fn otherwise(told: &[Value], heard: &[Value]) -> Vec<String> {
    let place = |turn: &Value| heard.iter().position(|other| other["id"] == turn["id"]);
    let places: Vec<Option<usize>> = told.iter().map(place).collect();
    let mut lines = Vec::new();
    if !places.iter().copied().eq((0..heard.len()).map(Some)) {
        let names = places.iter().map(|place| match place {
            Some(at) => (at + 1).to_string(),
            None => "another".to_owned(),
        });
        let names = names.collect::<Vec<_>>().join(", ");
        lines.push(format!("turns [{names}] of the {} heard", heard.len()));
    }
    for (turn, at) in told.iter().zip(places) {
        let Some(at) = at else { continue };
        let mut names = BTreeSet::new();
        collect(turn, &heard[at], "", &mut names);
        if !names.is_empty() {
            let status = turn["status"].as_str().unwrap_or_default();
            let names = names.into_iter().collect::<Vec<_>>().join(", ");
            lines.push(format!("turn {}, {status}: {names}", at + 1));
        }
    }
    lines
}

fn collect<'a>(told: &'a Value, heard: &'a Value, name: &'a str, names: &mut BTreeSet<&'a str>) {
    match (told, heard) {
        _ if told == heard => {}
        (Value::Object(told), Value::Object(heard)) => {
            for name in told.keys().chain(heard.keys()) {
                match (told.get(name), heard.get(name)) {
                    (Some(told), Some(heard)) => collect(told, heard, name, names),
                    _ => {
                        names.insert(name);
                    }
                }
            }
        }
        (Value::Array(told), Value::Array(heard)) if told.len() == heard.len() => {
            for (told, heard) in told.iter().zip(heard) {
                collect(told, heard, name, names);
            }
        }
        _ => {
            names.insert(name);
        }
    }
}
