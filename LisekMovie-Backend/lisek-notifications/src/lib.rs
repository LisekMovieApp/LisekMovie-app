//! Faza 52: messages about events, for Discord, Telegram, ntfy, Gotify, Slack
//! and any program that takes a webhook.
//!
//! This crate only makes messages: [`note`] puts an event into words (Polish
//! or English, [`i18n`]), [`template`] lets the administrator choose them,
//! [`format`] gives them the form of a service, [`sign`] signs a webhook,
//! [`target`] checks and hides addresses and tokens, [`retry`] says when to
//! try again. Who gets what, and sending it, is the server's job
//! (`lisek_server::notify`); nothing here opens a connection.

pub mod format;
pub mod i18n;
pub mod kinds;
pub mod note;
pub mod retry;
pub mod sample;
pub mod sign;
pub mod target;
pub mod template;
pub mod text;

pub use i18n::Lang;
pub use note::Note;
