//! What our relay cut from a line too long for it. The line itself says so, with the way to each
//! text; here an item keeps that with it, so that a history made of items has it too.

use serde_json::{Value, json};

pub const NAME: &str = "_cut";

/// From the line to the items the texts are in. What was cut from no item stays with the line.
pub fn hand_down(line: &mut Value) {
    let cuts = line
        .as_object_mut()
        .and_then(|fields| fields.remove(NAME))
        .unwrap_or_default();
    for cut in cuts.as_array().into_iter().flatten() {
        let way = cut["at"].as_str().expect("a way");
        let mut ends = way.rmatch_indices('/').map(|(end, _)| end);
        let is_item = |value: &Value| value["id"].is_string() && value["type"].is_string();
        let item = ends.find(|end| line.pointer(&way[..*end]).is_some_and(is_item));
        let (holder, way) = way.split_at(item.unwrap_or(0));
        let holder = line.pointer_mut(holder).expect("the item");
        let mut noted = holder[NAME].as_array().cloned().unwrap_or_default();
        noted.push(json!({ "at": way, "total": cut["total"] }));
        holder[NAME] = json!(noted);
    }
}

/// As the relay sends it.
pub fn take_up(line: &mut Value) {
    let mut cuts = Vec::new();
    collect(line, &mut String::new(), &mut cuts);
    if !cuts.is_empty() {
        line[NAME] = json!(cuts);
    }
}

fn collect(value: &mut Value, way: &mut String, cuts: &mut Vec<Value>) {
    let here = way.len();
    match value {
        Value::Array(entries) => {
            for (at, entry) in entries.iter_mut().enumerate() {
                way.push_str(&format!("/{at}"));
                collect(entry, way, cuts);
                way.truncate(here);
            }
        }
        Value::Object(fields) => {
            let own = fields.remove(NAME).unwrap_or_default();
            for cut in own.as_array().into_iter().flatten() {
                let at = format!("{way}{}", cut["at"].as_str().expect("a way"));
                cuts.push(json!({ "at": at, "total": cut["total"] }));
            }
            for (name, entry) in fields {
                way.push('/');
                way.push_str(name);
                collect(entry, way, cuts);
                way.truncate(here);
            }
        }
        _ => {}
    }
}
