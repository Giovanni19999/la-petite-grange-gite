//! HTTPS client shared by the adapters of the external services (Brevo, Stripe).

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;

/// A client with the Mozilla root certificates and a time limit per request.
///
/// # Errors
///
/// The client cannot be built.
pub fn https_client(timeout: Duration) -> anyhow::Result<reqwest::Client> {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .context("cannot set up TLS")?
    .with_root_certificates(roots)
    .with_no_client_auth();
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .timeout(timeout)
        .build()
        .context("cannot build the HTTP client")
}
