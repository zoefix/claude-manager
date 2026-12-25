//! The skills a conversation can use, as `skills/list` has them for its folder: the person's, the
//! project's and those that come with Codex.

use cm_chat_proto::desktop::DesktopSlashCommand;
use cm_chat_proto::limits::cut_chars;
use serde_json::{Value, json};

use super::{COMMANDS, command_of};
use crate::codex::wire::{list, text};

/// Skills offered, and how much is said of each.
const MAX_SKILLS: usize = 200;
const MAX_NAME_CHARS: usize = 100;
const MAX_ABOUT_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::codex) struct Skill {
    name: String,
    /// Its `SKILL.md`, in Linux.
    path: String,
    about: String,
}

impl Skill {
    /// The part of a message that has the model read it.
    pub(in crate::codex) fn part(&self) -> Value {
        json!({ "type": "skill", "name": self.name, "path": self.path })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::codex) struct Skills(Vec<Skill>);

impl Skills {
    /// The answer to `skills/list`: those that are on and have a name a command can have, the
    /// first of each name.
    pub(in crate::codex) fn read(answer: &Value) -> Self {
        let mut skills: Vec<Skill> = Vec::new();
        let folders = list(answer, "data").iter();
        for one in folders.flat_map(|folder| list(folder, "skills")) {
            let Some(skill) = skill_of(one) else { continue };
            let is_known = skills.iter().any(|known| known.name == skill.name);
            if !is_known && skills.len() < MAX_SKILLS {
                skills.push(skill);
            }
        }
        Self(skills)
    }

    /// The skill `words` name after their slash, and what else they say.
    pub(in crate::codex) fn picked<'a>(&self, words: &'a str) -> Option<(&Skill, &'a str)> {
        let (name, rest) = command_of(words)?;
        let skill = self.0.iter().find(|skill| skill.name == name)?;
        Some((skill, rest))
    }

    pub(in crate::codex) fn commands(&self) -> impl Iterator<Item = DesktopSlashCommand> {
        self.0.iter().map(|skill| DesktopSlashCommand {
            name: skill.name.clone(),
            description: skill.about.clone(),
            is_skill: true,
        })
    }

    pub(in crate::codex) fn bytes(&self) -> usize {
        let bytes = |skill: &Skill| skill.name.len() + skill.path.len() + skill.about.len() + 72;
        self.0.iter().map(bytes).sum()
    }
}

/// `words` of a message as they were typed. A skill goes as a part of its own beside them, and
/// stands before them as the command it is here; the terminal has its name in them already.
pub(in crate::codex) fn with_skills(parts: &[Value], words: String) -> String {
    let skills = parts
        .iter()
        .filter(|part| text(part, "type") == Some("skill"));
    let names = skills.filter_map(|skill| text(skill, "name"));
    let mut said: Vec<String> = names
        .filter(|name| !name.is_empty() && !words.contains(&format!("${name}")))
        .map(|name| format!("/{name}"))
        .collect();
    if !words.is_empty() {
        said.push(words);
    }
    said.join(" ")
}

fn skill_of(one: &Value) -> Option<Skill> {
    let is_off = one.get("enabled") == Some(&Value::Bool(false));
    let name = text(one, "name").filter(|name| is_command_name(name))?;
    let path = text(one, "path").filter(|path| !path.is_empty())?;
    if is_off || COMMANDS.contains(&name) {
        return None;
    }
    let shown = one.get("interface").unwrap_or(&Value::Null);
    let about = [
        text(shown, "shortDescription"),
        text(one, "shortDescription"),
        text(one, "description"),
    ];
    let mut about = about.into_iter().flatten().map(on_one_line);
    let about = about.find(|about| !about.is_empty());
    Some(Skill {
        name: name.to_owned(),
        path: path.to_owned(),
        about: cut_chars(&about.unwrap_or_default(), MAX_ABOUT_CHARS).to_owned(),
    })
}

fn on_one_line(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One word, and no path.
fn is_command_name(name: &str) -> bool {
    let is_plain = |c: char| !c.is_whitespace() && !c.is_control() && c != '/';
    !name.is_empty() && name.chars().count() <= MAX_NAME_CHARS && name.chars().all(is_plain)
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn skill(name: &str, about: &str) -> Value {
        json!({
            "name": name,
            "description": about,
            "path": format!("/home/lab/skills/{name}/SKILL.md"),
            "scope": "user",
            "enabled": true,
        })
    }

    fn listed(skills: Value) -> Skills {
        Skills::read(&json!({ "data": [{ "cwd": "/w", "skills": skills, "errors": [] }] }))
    }

    fn offered(skills: &Skills) -> Vec<(String, String)> {
        let commands = skills.commands();
        let commands = commands.map(|command| {
            assert!(command.is_skill);
            (command.name, command.description)
        });
        commands.collect()
    }

    #[test]
    fn offers_the_skills_that_can_be_named() {
        let mut off = skill("off", "Switched off");
        off["enabled"] = json!(false);
        let mut shown = skill("deck", "A long text for the model");
        shown["shortDescription"] = json!("Makes slides");
        shown["interface"] =
            json!({ "displayName": "Slides", "shortDescription": "Makes\n decks" });
        let mut short = skill("sheet", "A long text for the model");
        short["shortDescription"] = json!("Makes sheets");
        short["interface"] = json!(null);
        let skills = listed(json!([
            skill("tidy", "Tidies\nup"),
            off,
            shown,
            short,
            skill("tidy", "Another one of that name"),
            skill("two words", ""),
            skill("a/b", ""),
            skill("compact", "Not the app's own"),
            skill("", ""),
            { "name": "nowhere" },
            3,
        ]));
        let words = |name: &str, about: &str| (name.to_owned(), about.to_owned());
        assert_eq!(
            offered(&skills),
            [
                words("tidy", "Tidies up"),
                words("deck", "Makes decks"),
                words("sheet", "Makes sheets"),
            ]
        );
    }

    #[test]
    fn finds_the_one_a_message_names() {
        let skills = listed(json!([skill("tidy", ""), skill("team:deck", "")]));
        let picked = |words: &str| {
            let (skill, rest) = skills.picked(words)?;
            Some((skill.name.clone(), rest.to_owned()))
        };
        let some = |name: &str, rest: &str| Some((name.to_owned(), rest.to_owned()));
        assert_eq!(picked("/tidy"), some("tidy", ""));
        assert_eq!(picked("/tidy  the\nform"), some("tidy", "the\nform"));
        assert_eq!(picked("/team:deck now"), some("team:deck", "now"));
        for words in [
            "tidy",
            "$tidy",
            "/tidyup",
            "/tidy/up",
            "/other",
            "see /tidy",
        ] {
            assert_eq!(picked(words), None, "{words}");
        }
        let (skill, _) = skills.picked("/tidy").expect("it is listed");
        let path = "/home/lab/skills/tidy/SKILL.md";
        assert_eq!(
            skill.part(),
            json!({ "type": "skill", "name": "tidy", "path": path })
        );
    }

    #[test]
    fn a_message_reads_as_it_was_typed() {
        let part = json!({ "type": "skill", "name": "tidy", "path": "/home/lab/tidy/SKILL.md" });
        let other = json!({ "type": "skill", "name": "deck", "path": "/home/lab/deck/SKILL.md" });
        let read = |parts: &[&Value], words: &str| {
            let parts: Vec<Value> = parts.iter().map(|part| (*part).clone()).collect();
            with_skills(&parts, words.to_owned())
        };
        assert_eq!(read(&[&part], "the\nform"), "/tidy the\nform");
        assert_eq!(read(&[&part], ""), "/tidy");
        assert_eq!(read(&[&part, &other], "it"), "/tidy /deck it");
        assert_eq!(read(&[&part], "use $tidy here"), "use $tidy here");
        assert_eq!(
            read(&[&json!({ "type": "text", "text": "hi" })], "hi"),
            "hi"
        );
        assert_eq!(read(&[&json!({ "type": "skill", "name": "" })], "hi"), "hi");
    }

    #[test]
    fn keeps_no_more_than_a_menu_can_show() {
        let many: Vec<Value> = (0..MAX_SKILLS + 5)
            .map(|at| skill(&format!("s{at}"), &"x".repeat(1000)))
            .collect();
        let skills = listed(json!(many));
        assert_eq!(skills.0.len(), MAX_SKILLS);
        assert!(
            offered(&skills)
                .iter()
                .all(|(_, about)| about.len() == MAX_ABOUT_CHARS)
        );
        assert!(skills.bytes() > MAX_SKILLS * MAX_ABOUT_CHARS);
        assert_eq!(listed(json!(null)), Skills::default());
        assert_eq!(Skills::read(&Value::Null), Skills::default());
    }
}
