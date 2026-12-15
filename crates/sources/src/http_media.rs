//! Shared HTTP client builder and seekable `symphonia_core::io::MediaSource` over HTTP.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use reqwest::header::{HeaderMap, HeaderValue, RANGE, USER_AGENT};
use reqwest::{Client, Response};
use symphonia_core::io::MediaSource;

use crate::config::SourceProxyConfig;

pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Build a `reqwest::Client` respecting optional per-source proxy or global outbound HTTP config.
pub fn build_http_client(proxy: Option<&SourceProxyConfig>, timeout: Duration) -> Client {
    let global = player::tools::http_config::get_outbound_http_config();
    let connect_timeout = global
        .connect_timeout
        .unwrap_or_else(|| Duration::from_secs(10));
    let effective_timeout = if timeout.is_zero() {
        connect_timeout
    } else {
        timeout
    };

    let mut builder = Client::builder()
        .connect_timeout(connect_timeout)
        .timeout(effective_timeout)
        .pool_max_idle_per_host(16)
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(60))
        .tcp_nodelay(true)
        .user_agent(DEFAULT_USER_AGENT)
        .redirect(reqwest::redirect::Policy::limited(10));

    if let Some(p) = proxy.filter(|p| p.is_configured()) {
        if let Ok(mut rp) = reqwest::Proxy::all(p.url.trim()) {
            if !p.username.is_empty() {
                rp = rp.basic_auth(&p.username, &p.password);
            }
            builder = builder.proxy(rp);
        }
    } else if let Some(gp) = global.proxy.as_ref() {
        if let Ok(mut rp) = reqwest::Proxy::all(gp.url.trim()) {
            if let (Some(u), Some(pw)) = (&gp.username, &gp.password) {
                if !u.is_empty() {
                    rp = rp.basic_auth(u, pw);
                }
            }
            builder = builder.proxy(rp);
        }
    }

    builder.build().unwrap_or_else(|_| Client::new())
}

/// Run an async future from a synchronous context (used inside `MediaSource::read` / `seek`).
pub fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        tokio::task::block_in_place(|| handle.block_on(fut))
    } else {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("failed to build fallback tokio runtime");
        rt.block_on(fut)
    }
}

fn block_on_with_handle<F: std::future::Future>(
    handle: &Option<tokio::runtime::Handle>,
    fut: F,
) -> F::Output {
    if let Some(h) = handle {
        tokio::task::block_in_place(|| h.block_on(fut))
    } else {
        block_on(fut)
    }
}

/// Streaming, range-seekable HTTP `MediaSource`.
pub struct HttpMediaSource {
    client: Client,
    url: String,
    headers: HeaderMap,
    response: Option<Response>,
    buffer: Bytes,
    buffer_pos: usize,
    pos: u64,
    content_length: Option<u64>,
    seekable: bool,
    rt_handle: Option<tokio::runtime::Handle>,
}

// Safety: `reqwest::Response` is `Send`, and `HttpMediaSource` is only accessed via `&mut self`.
unsafe impl Sync for HttpMediaSource {}

impl HttpMediaSource {
    /// Open an HTTP stream at byte offset 0.
    pub fn open(
        client: Client,
        url: String,
        extra_headers: &[(&str, &str)],
    ) -> player::Result<Self> {
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(DEFAULT_USER_AGENT));
        for &(k, v) in extra_headers {
            if let (Ok(name), Ok(val)) = (
                reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                headers.insert(name, val);
            }
        }

        let rt_handle = tokio::runtime::Handle::try_current().ok();
        let (response, content_length, seekable) =
            block_on(Self::connect(&client, &url, &headers, 0))?;

        Ok(Self {
            client,
            url,
            headers,
            response: Some(response),
            buffer: Bytes::new(),
            buffer_pos: 0,
            pos: 0,
            content_length,
            seekable,
            rt_handle,
        })
    }

    async fn connect(
        client: &Client,
        url: &str,
        headers: &HeaderMap,
        offset: u64,
    ) -> player::Result<(Response, Option<u64>, bool)> {
        let mut req = client.get(url).headers(headers.clone());
        if offset > 0 {
            req = req.header(RANGE, format!("bytes={offset}-"));
        }
        let resp = req.send().await.map_err(|e| {
            player::FriendlyException::suspicious("HTTP stream request failed.")
                .with_cause(e.to_string())
        })?;
        if !resp.status().is_success() {
            return Err(player::FriendlyException::suspicious(format!(
                "HTTP stream returned status {}",
                resp.status().as_u16()
            )));
        }

        let status = resp.status();
        let accept_ranges = resp
            .headers()
            .get(reqwest::header::ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("bytes"));
        let cl = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .map(|len| if status == reqwest::StatusCode::PARTIAL_CONTENT { len + offset } else { len });
        let seekable = accept_ranges && cl.is_some();
        Ok((resp, cl, seekable))
    }

    fn run_async<F: std::future::Future>(&self, fut: F) -> F::Output {
        if let Some(ref handle) = self.rt_handle {
            tokio::task::block_in_place(|| handle.block_on(fut))
        } else {
            block_on(fut)
        }
    }
}

impl Read for HttpMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }

        if self.buffer_pos < self.buffer.len() {
            let avail = &self.buffer[self.buffer_pos..];
            let n = avail.len().min(buf.len());
            buf[..n].copy_from_slice(&avail[..n]);
            self.buffer_pos += n;
            self.pos += n as u64;
            return Ok(n);
        }

        let Some(resp) = self.response.as_mut() else {
            return Ok(0);
        };

        let chunk = block_on_with_handle(&self.rt_handle, resp.chunk());
        match chunk {
            Ok(Some(bytes)) => {
                if bytes.is_empty() {
                    return self.read(buf);
                }
                let n = bytes.len().min(buf.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                self.buffer = bytes;
                self.buffer_pos = n;
                self.pos += n as u64;
                Ok(n)
            }
            Ok(None) => {
                self.response = None;
                Ok(0)
            }
            Err(e) => Err(io::Error::new(io::ErrorKind::Other, e.to_string())),
        }
    }
}

impl Seek for HttpMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        if !self.seekable {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "HTTP source is not seekable",
            ));
        }
        let target = match pos {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::Current(delta) => self.pos as i64 + delta,
            SeekFrom::End(delta) => {
                let len = self.content_length.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::Unsupported, "unknown content length")
                })?;
                len as i64 + delta
            }
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "negative seek position",
            ));
        }
        let target = target as u64;
        if target == self.pos {
            return Ok(self.pos);
        }

        // Fast path: seek within current buffer.
        let buf_start = self.pos.saturating_sub(self.buffer_pos as u64);
        let buf_end = buf_start + self.buffer.len() as u64;
        if target >= buf_start && target <= buf_end {
            self.buffer_pos = (target - buf_start) as usize;
            self.pos = target;
            return Ok(self.pos);
        }

        self.buffer = Bytes::new();
        self.buffer_pos = 0;
        let client = self.client.clone();
        let url = self.url.clone();
        let headers = self.headers.clone();
        let (resp, _, _) = self
            .run_async(Self::connect(&client, &url, &headers, target))
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.message))?;
        self.response = Some(resp);
        self.pos = target;
        Ok(self.pos)
    }
}

impl MediaSource for HttpMediaSource {
    fn is_seekable(&self) -> bool {
        self.seekable
    }

    fn byte_len(&self) -> Option<u64> {
        self.content_length
    }
}

/// Shared track encoding helper: JSON-serialize `(identifier, title, author, length, is_stream, uri, artwork_url, isrc, extra)`.
pub fn encode_json_payload(val: &serde_json::Value, out: &mut Vec<u8>) -> player::Result<()> {
    let bytes = serde_json::to_vec(val).map_err(|e| {
        player::FriendlyException::fault("Failed to encode track").with_cause(e.to_string())
    })?;
    out.extend_from_slice(&bytes);
    Ok(())
}

pub fn decode_json_payload(data: &[u8]) -> Option<serde_json::Value> {
    serde_json::from_slice(data).ok()
}

/// Check if an Arc-wrapped client is available; convenience wrapper.
pub fn shared_client(proxy: Option<&SourceProxyConfig>) -> Arc<Client> {
    Arc::new(build_http_client(proxy, Duration::from_secs(15)))
}
