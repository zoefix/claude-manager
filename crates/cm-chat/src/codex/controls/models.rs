//! What the account's Codex offers: which model a name stands for, and the efforts it takes.

use cm_chat_proto::ModelChoice;

/// The official efforts, the lowest first.
const EFFORTS: [&str; 8] = [
    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// The models on offer. While nobody told any, whatever is asked for may be.
#[derive(Debug, Clone, Default)]
pub(super) struct Offered(Vec<ModelChoice>);

impl Offered {
    pub(super) fn new(models: Vec<ModelChoice>) -> Self {
        Self(models)
    }

    pub(super) fn models(&self) -> &[ModelChoice] {
        &self.0
    }

    /// The row of a model, by its id or by the name it stands for.
    pub(super) fn row(&self, name: &str) -> Option<&ModelChoice> {
        let by_id = self.0.iter().find(|row| row.id == name);
        by_id.or_else(|| self.0.iter().find(|row| row.model.as_deref() == Some(name)))
    }

    /// Whether the list has the model, as far as there is one.
    pub(super) fn may_have(&self, name: &str) -> bool {
        self.0.is_empty() || self.row(name).is_some()
    }

    /// What the server calls the model.
    pub(super) fn official<'a>(&'a self, name: &'a str) -> &'a str {
        self.row(name)
            .map_or(name, |row| row.model.as_deref().unwrap_or(&row.id))
    }

    pub(super) fn is_same(&self, one: &str, other: &str) -> bool {
        self.official(one) == self.official(other)
    }

    /// The efforts the model takes; none where nobody told.
    pub(super) fn efforts(&self, name: &str) -> Option<&[String]> {
        self.row(name)?.efforts.as_deref()
    }

    /// Whether the model takes `level`, as far as anybody told.
    pub(super) fn takes(&self, name: &str, level: &str) -> bool {
        self.efforts(name)
            .is_none_or(|efforts| efforts.iter().any(|known| known == level))
    }

    /// `level` where the model takes it, else the nearest it does, the lower of two; none where
    /// there is no telling which is near.
    pub(super) fn nearest(&self, name: &str, level: &str) -> Option<String> {
        if self.takes(name, level) {
            return Some(level.to_owned());
        }
        let wanted = rank(level)?;
        self.efforts(name)?
            .iter()
            .filter_map(|known| Some((rank(known)?, known)))
            .min_by_key(|(at, _)| (at.abs_diff(wanted), *at))
            .map(|(_, known)| known.clone())
    }
}

fn rank(level: &str) -> Option<usize> {
    EFFORTS.iter().position(|known| *known == level)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, model: Option<&str>, efforts: Option<&[&str]>) -> ModelChoice {
        ModelChoice {
            id: id.to_owned(),
            label: id.to_owned(),
            model: model.map(str::to_owned),
            efforts: efforts.map(|levels| levels.iter().map(|level| (*level).to_owned()).collect()),
            ..ModelChoice::default()
        }
    }

    #[test]
    fn knows_a_model_by_its_id_and_by_the_name_it_stands_for() {
        let offered = Offered::new(vec![
            row("sol", Some("gpt-6.2-sol"), None),
            row("gpt-5.5", None, None),
        ]);
        for name in ["sol", "gpt-6.2-sol"] {
            assert_eq!(offered.official(name), "gpt-6.2-sol");
            assert!(offered.may_have(name), "{name}");
        }
        assert!(offered.is_same("sol", "gpt-6.2-sol"));
        assert!(!offered.is_same("sol", "gpt-5.5"));
        assert_eq!(offered.official("gpt-5.5"), "gpt-5.5");
        assert_eq!(offered.official("gpt-5.2"), "gpt-5.2", "in no list");
        assert!(!offered.may_have("gpt-5.2"));
    }

    #[test]
    fn rules_nothing_out_where_nobody_told() {
        let unknown = Offered::default();
        assert!(unknown.may_have("gpt-5.5") && unknown.takes("gpt-5.5", "high"));
        assert_eq!(unknown.efforts("gpt-5.5"), None);
        let silent = Offered::new(vec![row("gpt-5.5", None, None)]);
        assert!(silent.takes("gpt-5.5", "high"));
        assert_eq!(silent.nearest("gpt-5.5", "high").as_deref(), Some("high"));
    }

    #[test]
    fn finds_the_nearest_effort_a_model_takes() {
        let offered = Offered::new(vec![
            row("full", None, Some(&["low", "medium", "high", "xhigh"])),
            row("sparse", None, Some(&["low", "xhigh"])),
            row("odd", None, Some(&["persistent"])),
            row("plain", None, Some(&[])),
        ]);
        for (model, level, nearest) in [
            ("full", "medium", Some("medium")),
            ("full", "ultra", Some("xhigh")),
            ("full", "max", Some("xhigh")),
            ("full", "none", Some("low")),
            ("full", "minimal", Some("low")),
            ("sparse", "medium", Some("low")),
            ("sparse", "high", Some("xhigh")),
            // No telling where it stands among the others.
            ("full", "persistent", None),
            ("odd", "high", None),
            ("plain", "high", None),
        ] {
            assert_eq!(
                offered.nearest(model, level).as_deref(),
                nearest,
                "{level} of {model}"
            );
        }
    }

    #[test]
    fn takes_the_lower_of_two_efforts_as_near() {
        let offered = Offered::new(vec![row("sparse", None, Some(&["high", "low"]))]);
        assert_eq!(offered.nearest("sparse", "medium").as_deref(), Some("low"));
    }
}
