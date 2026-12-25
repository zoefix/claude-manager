use crate::id::InstanceId;
use crate::instance::Slot;
use crate::provider::Provider;

/// How a user or client refers to an account.
///
/// Text is resolved in this order: UUID, slot number (`2`), command name (`claude2`, `codex2`),
/// then name (case-insensitive). Every command of a slot means its account, whichever agents that
/// has. Name rules forbid the first three shapes, so at most one account can match; only an account
/// named before `codexN` was a command may still be called one, and is then meant first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstanceRef {
    Id(InstanceId),
    Slot(Slot),
    /// The account called that, else the one in the slot.
    NameOrSlot(String, Slot),
    Name(String),
}

impl InstanceRef {
    pub fn parse(input: &str) -> Self {
        let text = input.trim();
        if let Ok(id) = text.parse::<InstanceId>() {
            return Self::Id(id);
        }
        if let Some(slot) = parse_slot(text) {
            return Self::Slot(slot);
        }
        match parse_command(text) {
            Some((provider, slot)) if is_reserved(provider) => Self::Slot(slot),
            Some((_, slot)) => Self::NameOrSlot(text.to_owned(), slot),
            None => Self::Name(text.to_owned()),
        }
    }
}

/// Parses `claudeN` or `codexN` (case-insensitive) into whom it opens and its slot.
pub fn parse_command(text: &str) -> Option<(Provider, Slot)> {
    let (provider, digits) = command_parts(text)?;
    Some((provider, parse_slot(digits)?))
}

/// Whether `text` has the shape of a `claudeN` or `codexN` command, even with an impossible slot.
pub fn is_command_name(text: &str) -> bool {
    command_parts(text).is_some()
}

/// Whether `text` has the shape of a command no account was ever called.
pub(crate) fn is_reserved_name(text: &str) -> bool {
    command_parts(text).is_some_and(|(provider, _)| is_reserved(provider))
}

/// Whether names never had the shape of `provider`'s commands. Codex's came later.
fn is_reserved(provider: Provider) -> bool {
    provider.is_claude()
}

fn command_parts(text: &str) -> Option<(Provider, &str)> {
    Provider::ALL.into_iter().find_map(|provider| {
        let (prefix, digits) = text.split_at_checked(provider.as_str().len())?;
        let is_digits = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
        (prefix.eq_ignore_ascii_case(provider.as_str()) && is_digits).then_some((provider, digits))
    })
}

/// Accepts plain ASCII digits only; `u32::from_str` would also take a leading `+`.
fn parse_slot(text: &str) -> Option<Slot> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u32>().ok().and_then(Slot::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_each_reference_shape() {
        let id = InstanceId::generate();
        assert_eq!(InstanceRef::parse(&id.to_string()), InstanceRef::Id(id));
        assert_eq!(
            InstanceRef::parse("2"),
            InstanceRef::Slot(Slot::new(2).unwrap())
        );
        assert_eq!(
            InstanceRef::parse("Claude12"),
            InstanceRef::Slot(Slot::new(12).unwrap())
        );
        assert_eq!(
            InstanceRef::parse(" Work "),
            InstanceRef::Name("Work".into())
        );
        assert_eq!(InstanceRef::parse("+2"), InstanceRef::Name("+2".into()));
        assert_eq!(InstanceRef::parse("0"), InstanceRef::Name("0".into()));
        assert_eq!(
            InstanceRef::parse("claude"),
            InstanceRef::Name("claude".into())
        );
    }

    #[test]
    fn a_command_is_whom_it_opens_and_digits() {
        let command = |text: &str| parse_command(text).map(|(whom, slot)| (whom, slot.get()));
        assert_eq!(command("claude3"), Some((Provider::Claude, 3)));
        assert_eq!(command("codex3"), Some((Provider::Codex, 3)));
        assert_eq!(command("CODEX12"), Some((Provider::Codex, 12)));
        for other in [
            "claude", "claude-3", "claude0", "cläude3", "codex", "codex 3", "codex0", "codexx3",
            "codéx3",
        ] {
            assert_eq!(command(other), None, "{other:?}");
        }
        assert!(is_command_name("claude0") && is_command_name("codex0"));
    }

    #[test]
    fn a_name_like_a_codex_command_goes_before_the_slot() {
        assert_eq!(
            InstanceRef::parse(" Codex2 "),
            InstanceRef::NameOrSlot("Codex2".into(), Slot::new(2).unwrap())
        );
        assert_eq!(
            InstanceRef::parse("codex0"),
            InstanceRef::Name("codex0".into())
        );
        assert_eq!(
            InstanceRef::parse("codex"),
            InstanceRef::Name("codex".into())
        );
        assert!(is_reserved_name("claude2") && !is_reserved_name("codex2"));
    }
}
