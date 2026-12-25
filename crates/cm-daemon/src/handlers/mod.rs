//! One module per method family. Handlers validate input, change the store, keep account
//! actors informed, and publish events carrying the changed entities.

pub(crate) mod auth;
pub(crate) mod browser;
pub(crate) mod codex;
pub(crate) mod components;
pub(crate) mod engine;
pub(crate) mod folders;
pub(crate) mod hardware;
pub(crate) mod instances;
pub(crate) mod instructions;
pub(crate) mod login;
pub(crate) mod mcp;
pub(crate) mod preferences;
pub(crate) mod proxies;
mod region_choice;
pub(crate) mod storage;
pub(crate) mod system;
pub(crate) mod update;
