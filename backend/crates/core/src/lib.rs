//! cleave-backend-core: shared library for the CLEAVE Rust backend.

pub mod book;
pub mod bs;
pub mod config;
pub mod db;
pub mod markets;
pub mod oracle;
pub mod pda;
pub mod rpc;
pub mod teardown;
pub mod wire;

/// Generated on-chain account types + instruction builders.
pub use cleave_sdk as sdk;

/// Initialise tracing from RUST_LOG / CLEAVE_LOG_JSON. Call once at service start.
pub fn init_tracing(scope: &str) {
    use tracing_subscriber::{fmt, EnvFilter};
    let filter = EnvFilter::try_from_env("CLEAVE_LOG")
        .or_else(|_| EnvFilter::try_from_default_env())
        .unwrap_or_else(|_| EnvFilter::new("info"));
    let builder = fmt().with_env_filter(filter).with_target(false);
    if std::env::var("CLEAVE_LOG_JSON").as_deref() == Ok("1") {
        builder.json().init();
    } else {
        builder.init();
    }
    tracing::info!(service = scope, "starting");
}
