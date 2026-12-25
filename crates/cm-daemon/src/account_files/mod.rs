//! The files of accounts that go: deleting one, or removing all data. An account's Linux disk may
//! be in a folder on another disk (`docs/data-model.md`), called a place here. That disk can be
//! away, and another computer may use the place too. So what goes is only what the database says
//! is this account's, and only after looking that it is; what cannot be reached is written down,
//! told, and deleted once it is back.

mod aside;
mod cut_short;
mod folders;
mod leftovers;
mod look;
mod trash;

pub(crate) use aside::{SetAside, other_copy};
pub(crate) use cut_short::undo_cut_short;
pub(crate) use folders::erase_folders;
pub(crate) use leftovers::follow;
pub(crate) use look::{check_account, check_place, within_limit};
