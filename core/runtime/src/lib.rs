//! Shared runtime for all flowy services.
//!
//! Every service is a small HTTP server that follows the same operating rules
//! (12-factor): configuration from the environment, JSON logs on stdout, a
//! `/health` endpoint and a graceful shutdown on `SIGTERM`. Keeping these rules
//! in one place means a service's `main` only has to provide its routes.
//!
//! It also holds what every API shares: the caller [`Identity`] from the
//! gateway headers, what API keys may do ([`scope`]), the [`Language`]s of
//! flowy's fixed texts, one [`ApiError`] format
//! and, with the `postgres` feature, the database connection.

mod error;
mod identity;
pub mod language;
#[cfg(feature = "postgres")]
pub mod postgres;
pub mod scope;

pub use error::ApiError;
pub use identity::{
    EVERYONE_ROLE, Identity, KEY_SCOPES_HEADER, USER_ADMIN_HEADER, USER_EMAIL_HEADER,
    USER_GROUPS_HEADER, USER_ID_HEADER, USER_NAME_HEADER, USER_ROLES_HEADER,
};
pub use language::Language;
pub use scope::Scope;

use std::future::Future;
use std::net::SocketAddr;
use std::process::ExitCode;

use axum::{Json, Router, routing::get};
use serde::Serialize;
use tokio::net::TcpListener;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

/// Error type for service setup, for example when the database is unreachable.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Port a service listens on when `PORT` is not set.
pub const DEFAULT_PORT: u16 = 8080;

/// Static identity and runtime configuration of a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceConfig {
    /// Short service name, used in logs and the health response.
    pub name: &'static str,
    /// Version of the service, usually `env!("CARGO_PKG_VERSION")`.
    pub version: &'static str,
    /// TCP port the HTTP server binds to on all interfaces.
    pub port: u16,
}

/// Configuration that could not be read from the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

impl ServiceConfig {
    /// Builds the configuration from an optional `PORT` value.
    ///
    /// # Errors
    ///
    /// Returns a [`ConfigError`] if `port` is set but not a valid TCP port.
    pub fn new(
        name: &'static str,
        version: &'static str,
        port: Option<&str>,
    ) -> Result<Self, ConfigError> {
        let port = match port {
            None => DEFAULT_PORT,
            Some(value) => value.parse().map_err(|_| {
                ConfigError(format!(
                    "PORT must be a number between 0 and 65535, got {value:?}"
                ))
            })?,
        };
        Ok(Self {
            name,
            version,
            port,
        })
    }

    /// Reads the configuration from the environment (`PORT`, default 8080).
    ///
    /// # Errors
    ///
    /// Returns a [`ConfigError`] if `PORT` is set but not a valid TCP port.
    pub fn from_env(name: &'static str, version: &'static str) -> Result<Self, ConfigError> {
        Self::new(name, version, std::env::var("PORT").ok().as_deref())
    }
}

/// Body of the `/health` response.
#[derive(Debug, Serialize)]
struct Health {
    status: &'static str,
    service: &'static str,
    version: &'static str,
}

/// Returns a router that serves `GET /health` for the given service.
pub fn health_router(config: &ServiceConfig) -> Router {
    let (service, version) = (config.name, config.version);
    Router::new().route(
        "/health",
        get(move || async move {
            Json(Health {
                status: "ok",
                service,
                version,
            })
        }),
    )
}

/// Initialises structured JSON logging on stdout.
///
/// The level comes from `RUST_LOG` (for example `info` or `flowy_store=debug`)
/// and defaults to `info`.
pub fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(filter)
        .with_current_span(false)
        .init();
}

/// Serves `app` plus `/health` until `SIGTERM` or Ctrl+C, then finishes open requests.
///
/// # Errors
///
/// Returns an I/O error if the port cannot be bound or the server fails.
pub async fn serve(config: &ServiceConfig, app: Router) -> std::io::Result<()> {
    let app = app.merge(health_router(config));
    let address = SocketAddr::from(([0, 0, 0, 0], config.port));
    let listener = TcpListener::bind(address).await?;
    info!(service = config.name, version = config.version, %address, "listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    info!(service = config.name, "stopped");
    Ok(())
}

/// Runs a service: logging, configuration from the environment, setup and the HTTP server.
///
/// This is the whole `main` of a service. `app` builds the routes, for example
/// after connecting to the database; it runs after logging is ready, so setup
/// errors are logged like everything else.
pub async fn run(
    name: &'static str,
    version: &'static str,
    app: impl Future<Output = Result<Router, BoxError>>,
) -> ExitCode {
    init_logging();
    let config = match ServiceConfig::from_env(name, version) {
        Ok(config) => config,
        Err(reason) => {
            error!(service = name, %reason, "invalid configuration");
            return ExitCode::FAILURE;
        }
    };
    let app = match app.await {
        Ok(app) => app,
        Err(reason) => {
            error!(service = name, %reason, "setup failed");
            return ExitCode::FAILURE;
        }
    };
    match serve(&config, app).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            error!(service = name, %reason, "server failed");
            ExitCode::FAILURE
        }
    }
}

/// Resolves when the process receives Ctrl+C or, on Unix, `SIGTERM`.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(reason) = tokio::signal::ctrl_c().await {
            error!(%reason, "cannot listen for Ctrl+C");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(reason) => {
                error!(%reason, "cannot listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    info!("shutdown signal received, finishing open requests");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[test]
    fn port_defaults_to_8080_when_unset() {
        let config = ServiceConfig::new("test", "0.0.0", None).unwrap();
        assert_eq!(config.port, DEFAULT_PORT);
    }

    #[test]
    fn port_is_read_from_value() {
        let config = ServiceConfig::new("test", "0.0.0", Some("9000")).unwrap();
        assert_eq!(config.port, 9000);
    }

    #[test]
    fn invalid_port_is_rejected() {
        assert!(ServiceConfig::new("test", "0.0.0", Some("not-a-port")).is_err());
    }

    #[tokio::test]
    async fn health_reports_service_name_and_version() {
        let config = ServiceConfig::new("test", "1.2.3", None).unwrap();
        let response = health_router(&config)
            .oneshot(Request::get("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], "ok");
        assert_eq!(json["service"], "test");
        assert_eq!(json["version"], "1.2.3");
    }
}
