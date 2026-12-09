//! The real HEAD client for size estimates: no proxy, no cookies, no
//! redirects (the caller checks each hop), and a resolver that refuses to
//! connect when a name points at a private or local address.

use std::time::Duration;

use ureq::Agent;
use ureq::config::Config;
use ureq::http::Uri;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use url::Url;

use crate::metadata::{Head, HeadResponse, is_public_address};

#[derive(Debug, Default)]
struct PublicOnly;

impl Resolver for PublicOnly {
    fn resolve(&self, uri: &Uri, config: &Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = DefaultResolver::default().resolve(uri, config, timeout)?;
        // Every address must be public, so a name cannot mix in a private one for a later retry.
        if found.iter().any(|a| !is_public_address(a.ip())) {
            return Err(ureq::Error::Io(std::io::Error::other("공개 배포 서버 주소만 조회합니다.")));
        }
        Ok(found)
    }
}

pub struct HttpHead {
    agent: Agent,
}

impl Default for HttpHead {
    fn default() -> Self {
        let version = env!("CARGO_PKG_VERSION").split('-').next().unwrap_or("2.0.0");
        let config = Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(8)))
            .user_agent(format!("Freshet/{version}"))
            .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
            .build();
        Self { agent: Agent::with_parts(config, DefaultConnector::default(), PublicOnly) }
    }
}

impl Head for HttpHead {
    fn head(&self, url: &Url, timeout: Duration) -> Result<HeadResponse, String> {
        let response = self
            .agent
            .head(url.as_str())
            .header("Accept-Encoding", "identity")
            .config()
            .timeout_global(Some(timeout))
            .build()
            .call()
            .map_err(|e| e.to_string())?;
        let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        Ok(HeadResponse {
            status: response.status().as_u16(),
            location: header("location"),
            content_type: header("content-type"),
            content_length: header("content-length").and_then(|v| v.trim().parse().ok()),
        })
    }
}


/// Release assets (feed, signature, MSI), bounded by the caller. Also used by the
/// elevated `--install-msi` step, which clears proxy variables first and checks the
/// signature, length and SHA-256 itself.
pub fn release_download(url: &str) -> Result<impl std::io::Read, String> {
    let config = Agent::config_builder()
        .user_agent(concat!("Freshet/", env!("CARGO_PKG_VERSION")))
        .timeout_global(Some(Duration::from_secs(180)))
        .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
        .build();
    config.new_agent().get(url).header("Accept-Encoding", "identity").call()
        .map(|r| r.into_body().into_reader()).map_err(|e| e.to_string())
}
