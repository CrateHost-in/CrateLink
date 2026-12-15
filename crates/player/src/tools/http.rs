//! HTTP client wrapper with proxy, route-planner IP binding, timeouts, and retries.

use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::Duration;

use reqwest::blocking::Client as BlockingClient;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};

use crate::error::{FriendlyException, Result, Severity};
use crate::tools::http_config::{get_outbound_http_config, send_error_detail, OutboundHttpConfig};
use crate::tools::json::JsonBrowser;

static DEFAULT_BLOCKING_CLIENT: OnceLock<BlockingClient> = OnceLock::new();

/// Response from an [`HttpInterface`] request.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}

impl HttpResponse {
    /// HTTP status code.
    pub fn status(&self) -> u16 {
        self.status
    }

    /// Returns `true` for `2xx` status codes.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Raw response body bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.body
    }

    /// Decode response body as UTF-8 text.
    pub fn text(&self) -> Result<String> {
        String::from_utf8(self.body.clone()).map_err(|e| {
            FriendlyException::suspicious("Invalid UTF-8 in HTTP response").with_cause(e.to_string())
        })
    }

    /// Parse response body as JSON into a [`JsonBrowser`].
    pub fn json(&self) -> Result<JsonBrowser> {
        JsonBrowser::parse_bytes(&self.body).map_err(|e| {
            FriendlyException::suspicious("Invalid JSON in HTTP response").with_cause(e.to_string())
        })
    }
}

/// Outbound HTTP client honoring [`OutboundHttpConfig`] (proxy, IP route planner, timeouts).
#[derive(Clone)]
pub struct HttpInterface {
    timeout: Duration,
}

impl Default for HttpInterface {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpInterface {
    /// Create a new [`HttpInterface`] with a 15-second default request timeout.
    pub fn new() -> Self {
        Self {
            timeout: Duration::from_secs(15),
        }
    }

    /// Set the total request timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Perform a synchronous HTTP `GET` request.
    pub fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse> {
        self.execute(reqwest::Method::GET, url, headers, None)
    }

    /// Perform a synchronous HTTP `POST` request with a JSON body.
    pub fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: String,
    ) -> Result<HttpResponse> {
        let mut all_headers = headers.to_vec();
        all_headers.push(("Content-Type", "application/json"));
        self.execute(reqwest::Method::POST, url, &all_headers, Some(body))
    }

    fn execute(
        &self,
        method: reqwest::Method,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<String>,
    ) -> Result<HttpResponse> {
        let cfg = get_outbound_http_config();
        let max_attempts = cfg.retry_attempts.max(1);
        let header_map = build_headers(headers)?;

        let mut last_err: Option<FriendlyException> = None;

        for attempt in 0..max_attempts {
            let local_ip = cfg
                .route_planner
                .as_ref()
                .and_then(|planner| planner.next_address());

            let client = self.client_for(&cfg, local_ip)?;
            let mut req = client.request(method.clone(), url).headers(header_map.clone());
            if let Some(ref b) = body {
                req = req.body(b.clone());
            }

            match req.send() {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    if status == 429 {
                        if let (Some(ip), Some(planner)) = (local_ip, cfg.route_planner.as_ref()) {
                            planner.mark_failing(ip);
                        }
                        if attempt + 1 < max_attempts {
                            continue;
                        }
                    }
                    let bytes = resp.bytes().map_err(|e| {
                        FriendlyException::suspicious("HTTP response read failed.")
                            .with_cause(send_error_detail(&e))
                    })?;
                    return Ok(HttpResponse {
                        status,
                        body: bytes.to_vec(),
                    });
                }
                Err(err) => {
                    let detail = send_error_detail(&err);
                    last_err = Some(
                        FriendlyException::new("HTTP request failed.", Severity::Suspicious)
                            .with_cause(detail),
                    );
                    if attempt + 1 < max_attempts && (err.is_connect() || err.is_timeout()) {
                        continue;
                    }
                    break;
                }
            }
        }

        Err(last_err.unwrap_or_else(|| FriendlyException::suspicious("HTTP request failed.")))
    }

    fn client_for(
        &self,
        cfg: &OutboundHttpConfig,
        local_ip: Option<IpAddr>,
    ) -> Result<BlockingClient> {
        if cfg.proxy.is_none() && local_ip.is_none() && self.timeout == Duration::from_secs(15) {
            if let Some(client) = DEFAULT_BLOCKING_CLIENT.get() {
                return Ok(client.clone());
            }
            let built = build_blocking_client(cfg, None, self.timeout)?;
            let _ = DEFAULT_BLOCKING_CLIENT.set(built.clone());
            return Ok(built);
        }
        build_blocking_client(cfg, local_ip, self.timeout)
    }
}

fn build_blocking_client(
    cfg: &OutboundHttpConfig,
    local_ip: Option<IpAddr>,
    timeout: Duration,
) -> Result<BlockingClient> {
    let mut builder = BlockingClient::builder()
        .timeout(timeout)
        .pool_max_idle_per_host(8)
        .user_agent("CrateLink/4.8.10");

    if let Some(connect_timeout) = cfg.connect_timeout {
        builder = builder.connect_timeout(connect_timeout);
    }
    if let Some(ip) = local_ip {
        builder = builder.local_address(ip);
    }
    if let Some(ref proxy_cfg) = cfg.proxy {
        let mut proxy = reqwest::Proxy::all(&proxy_cfg.url).map_err(|e| {
            FriendlyException::fault("Invalid outbound proxy URL").with_cause(e.to_string())
        })?;
        if let (Some(u), Some(p)) = (&proxy_cfg.username, &proxy_cfg.password) {
            proxy = proxy.basic_auth(u, p);
        }
        builder = builder.proxy(proxy);
    }

    builder.build().map_err(|e| {
        FriendlyException::fault("Failed to build HTTP client").with_cause(e.to_string())
    })
}

fn build_headers(headers: &[(&str, &str)]) -> Result<HeaderMap> {
    let mut map = HeaderMap::with_capacity(headers.len());
    for (k, v) in headers {
        let name = HeaderName::from_bytes(k.as_bytes()).map_err(|e| {
            FriendlyException::fault("Invalid HTTP header name").with_cause(e.to_string())
        })?;
        let val = HeaderValue::from_str(v).map_err(|e| {
            FriendlyException::fault("Invalid HTTP header value").with_cause(e.to_string())
        })?;
        map.insert(name, val);
    }
    Ok(map)
}
