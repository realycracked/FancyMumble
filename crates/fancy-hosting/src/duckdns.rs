//! Pointing `<group>.duckdns.org` at whoever hosts.
//!
//! The update URL carries the account token, so neither the URL nor a
//! `reqwest` error (whose `Display` includes the URL) is ever logged: errors
//! are rebuilt from `without_url()` before they leave this module.

use std::net::IpAddr;
use std::time::Duration;

use crate::BoxFuture;

/// The DuckDNS update endpoint.
const UPDATE_URL: &str = "https://www.duckdns.org/update";
/// Whole-request timeout.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// The answer is `OK` or `KO`; anything longer is not DuckDNS.
const MAX_BODY_BYTES: usize = 1024;

/// Why an update failed. Never contains the token.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DuckDnsError {
    /// DuckDNS answered `KO`: wrong token or a subdomain of another account.
    #[error("DuckDNS refused the update (wrong token or subdomain)")]
    Rejected,
    /// The answer was neither `OK` nor `KO`.
    #[error("unexpected answer from DuckDNS: {0}")]
    Unexpected(String),
    /// The request did not complete.
    #[error("could not reach DuckDNS: {0}")]
    Network(String),
}

/// Something that can move the DuckDNS name.
pub trait DnsUpdater: Send + Sync + std::fmt::Debug {
    /// Point `domain` (bare subdomain) at `ip`; `None` lets DuckDNS use the
    /// address the request comes from.
    fn update<'a>(
        &'a self,
        domain: &'a str,
        token: &'a str,
        ip: Option<IpAddr>,
    ) -> BoxFuture<'a, Result<(), DuckDnsError>>;
}

/// Interpret DuckDNS's answer body.
pub fn interpret_response(body: &str) -> Result<(), DuckDnsError> {
    match body.trim() {
        "OK" => Ok(()),
        "KO" => Err(DuckDnsError::Rejected),
        other => Err(DuckDnsError::Unexpected(
            other.chars().take(40).filter(|c| !c.is_control()).collect(),
        )),
    }
}

/// The `ip=` value: the address, or empty to let DuckDNS detect it.
pub fn ip_param(ip: Option<IpAddr>) -> String {
    ip.map(|ip| ip.to_string()).unwrap_or_default()
}

/// The real DuckDNS, over HTTPS with rustls.
#[derive(Debug, Clone)]
pub struct DuckDns {
    client: reqwest::Client,
}

impl DuckDns {
    /// A client with a 10 s timeout that refuses plain HTTP and follows no
    /// redirect (a redirect would carry the token to another address).
    pub fn new() -> Result<Self, DuckDnsError> {
        let client = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| DuckDnsError::Network(e.without_url().to_string()))?;
        Ok(Self { client })
    }

    async fn send(
        &self,
        domain: &str,
        token: &str,
        ip: Option<IpAddr>,
    ) -> Result<(), DuckDnsError> {
        let ip = ip_param(ip);
        let query = [("domains", domain), ("token", token), ("ip", ip.as_str())];
        let response = self
            .client
            .get(UPDATE_URL)
            .query(&query)
            .send()
            .await
            .map_err(|e| DuckDnsError::Network(e.without_url().to_string()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(DuckDnsError::Unexpected(format!(
                "HTTP {}",
                status.as_u16()
            )));
        }
        let body = response
            .bytes()
            .await
            .map_err(|e| DuckDnsError::Network(e.without_url().to_string()))?;
        if body.len() > MAX_BODY_BYTES {
            return Err(DuckDnsError::Unexpected("oversized answer".into()));
        }
        interpret_response(&String::from_utf8_lossy(&body))
    }
}

impl DnsUpdater for DuckDns {
    fn update<'a>(
        &'a self,
        domain: &'a str,
        token: &'a str,
        ip: Option<IpAddr>,
    ) -> BoxFuture<'a, Result<(), DuckDnsError>> {
        Box::pin(async move {
            let result = self.send(domain, token, ip).await;
            match &result {
                Ok(()) => tracing::info!("DuckDNS name {domain} updated"),
                Err(e) => tracing::warn!("DuckDNS update of {domain} failed: {e}"),
            }
            result
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_interpretation() {
        assert_eq!(interpret_response("OK"), Ok(()));
        assert_eq!(interpret_response("OK\n"), Ok(()));
        assert_eq!(interpret_response("KO"), Err(DuckDnsError::Rejected));
        assert!(matches!(
            interpret_response("<html>"),
            Err(DuckDnsError::Unexpected(_))
        ));
        assert!(matches!(
            interpret_response(""),
            Err(DuckDnsError::Unexpected(_))
        ));
    }

    #[test]
    fn ip_parameter() {
        assert_eq!(ip_param(None), "");
        assert_eq!(
            ip_param(Some("100.101.102.103".parse().unwrap())),
            "100.101.102.103"
        );
    }

    #[test]
    fn client_builds() {
        assert!(DuckDns::new().is_ok());
    }
}
