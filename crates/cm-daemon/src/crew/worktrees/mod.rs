//! The crew's worktrees (`docs/crew.md`): their list with sizes, removal by hand, and spare
//! ones made ahead. Unmerged ones are only ever removed by the person.

mod clear;
mod list;
mod remove;
mod sizes;
mod spares;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Worktrees {
    sizes: sizes::Sizes,
}
