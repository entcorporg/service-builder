//! Domain model of a Service Builder project.
//!
//! A [`Project`] is what the visual editor edits and what `sb-codegen` turns into a
//! Cargo workspace of event-driven Rust services (gRPC for RPC, Kafka for events).

pub mod domains;
pub mod fragments;
pub mod maildesign;
pub mod names;
pub mod pods;
pub mod project;
pub mod sample;
pub mod sqlshape;
pub mod transaction;
pub mod typing;
pub mod validate;

#[cfg(test)]
mod journal_tests;

pub use domains::Domain;
pub use maildesign::{
    MailAlign, MailBlock, MailColumn, MailDesign, MailFont, MailSettings, render_html, render_text,
};
pub use pods::{AdminUi, Frontend, PodsConfig, ServiceRateLimit, TraefikConfig, TraefikHosts};
pub use project::*;
pub use validate::{Diagnostic, Severity, error_code_problem, has_errors, is_hex_color, validate};
