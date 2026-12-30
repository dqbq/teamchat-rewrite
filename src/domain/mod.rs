//! Pure domain rules shared by web handlers, API handlers and importers.
//!
//! Handlers stay thin: they parse input, call a rule here, and render.
//! Every rule is unit-tested in its own module, so CI proves behaviour
//! without a database.

pub mod agent;
pub mod member;
pub mod mention;
pub mod message;
pub mod owner;
pub mod pagination;
pub mod post;
pub mod presence;
pub mod rate_limit;
pub mod room;
pub mod search;
pub mod task;
pub mod chat;
pub mod legacy_import;
pub mod roster;
pub mod session;
pub mod import_runner;
pub mod posting;
pub mod seed_plan;
pub mod session_token;
pub mod composer;
pub mod system;
pub mod hardware;
pub mod io;
pub mod software;
pub mod ci;
pub mod thresholds;
pub mod alerts;
pub mod digest;
pub mod export;
pub mod history;
pub mod retention;
pub mod pin;
