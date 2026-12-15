//! Global outbound HTTP configuration, proxy settings, route planner trait, and error detail.

use std::error::Error as StdError;
use std::net::IpAddr;
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// Default total attempts per request (`1` initial + `10` retries).
pub const DEFAULT_RETRY_ATTEMPTS: u32 = 11;

/// Default TCP + TLS connect timeout.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// Outbound HTTP proxy configuration.
#[derive(Debug, Clone)]
pub struct HttpProxyConfig {
    /// Full proxy URL, e.g. `http://127.0.0.1:8888`.
    pub url: String,
    /// Optional proxy basic-auth username.
    pub username: Option<String>,
    /// Optional proxy basic-auth password.
    pub password: Option<String>,
}

/// Strategy for rotating outbound local IP addresses and tracking rate-limited IPs.
pub trait RoutePlanner: Send + Sync {
    /// Pick the next local IP address to bind for an outbound request.
    fn next_address(&self) -> Option<IpAddr>;

    /// Mark `address` as failing / rate-limited (e.g., on HTTP 429).
    fn mark_failing(&self, address: IpAddr);
}

/// Node-wide outbound HTTP configuration.
#[derive(Clone)]
pub struct OutboundHttpConfig {
    /// Optional HTTP proxy.
    pub proxy: Option<HttpProxyConfig>,
    /// Optional IP route planner.
    pub route_planner: Option<Arc<dyn RoutePlanner>>,
    /// TCP + TLS connect timeout.
    pub connect_timeout: Option<Duration>,
    /// Maximum attempts per request.
    pub retry_attempts: u32,
    /// Whether a 429 on a search request marks the IP as failing.
    pub search_triggers_fail: bool,
}

impl Default for OutboundHttpConfig {
    fn default() -> Self {
        Self {
            proxy: None,
            route_planner: None,
            connect_timeout: Some(DEFAULT_CONNECT_TIMEOUT),
            retry_attempts: DEFAULT_RETRY_ATTEMPTS,
            search_triggers_fail: true,
        }
    }
}

static OUTBOUND_CONFIG: RwLock<Option<OutboundHttpConfig>> = RwLock::new(None);

/// Install the global [`OutboundHttpConfig`].
pub fn set_outbound_http_config(config: OutboundHttpConfig) {
    let mut guard = OUTBOUND_CONFIG.write().unwrap_or_else(|e| e.into_inner());
    *guard = Some(config);
}

/// Read the current global [`OutboundHttpConfig`], or defaults if unset.
pub fn get_outbound_http_config() -> OutboundHttpConfig {
    let guard = OUTBOUND_CONFIG.read().unwrap_or_else(|e| e.into_inner());
    guard.clone().unwrap_or_default()
}

/// Format a [`reqwest::Error`] into machine-readable tokens for `crate::api::error_detail`.
///
/// Format:
/// `timeout=<bool> connect=<bool> body=<bool> decode=<bool> request=<bool> status=<opt> | caused by ...`
pub fn send_error_detail(err: &reqwest::Error) -> String {
    let status = err
        .status()
        .map(|s| format!("Some({})", s.as_u16()))
        .unwrap_or_else(|| "None".to_string());

    let mut out = format!(
        "timeout={} connect={} body={} decode={} request={} status={}",
        err.is_timeout(),
        err.is_connect(),
        err.is_body(),
        err.is_decode(),
        err.is_request(),
        status
    );

    let mut cur: Option<&(dyn StdError + 'static)> = err.source();
    while let Some(source) = cur {
        if let Some(io_err) = source.downcast_ref::<std::io::Error>() {
            out.push_str(&format!(
                " | io kind={:?} os={:?} msg={}",
                io_err.kind(),
                io_err.raw_os_error(),
                io_err
            ));
        } else {
            out.push_str(&format!(" | caused by {source}"));
        }
        cur = source.source();
    }

    out
}
