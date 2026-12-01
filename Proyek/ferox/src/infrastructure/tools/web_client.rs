//! Infrastructure Web Client — `web_fetch` (batas 2MB + SSRF guard tiap redirect) & `web_search` (DDG / JSON).

use crate::domain::policy::html::{html_to_text, parse_duckduckgo_html, SearchResultItem};
use crate::domain::policy::security::{is_private_ip, validate_url};
use crate::domain::ports::WebClientPort;
use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::redirect::Policy;
use reqwest::{Client, Response};
use serde_json::Value;
use std::env;
use std::time::Duration;

const USER_AGENT: &str = concat!("ferox/", env!("CARGO_PKG_VERSION"));
const MAX_REDIRECTS: usize = 5;
const MAX_RAW_BYTES: usize = 2 * 1024 * 1024;

pub struct ReqwestWebClient {
    http: Client,
}

impl Default for ReqwestWebClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ReqwestWebClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(15))
            .user_agent(USER_AGENT)
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { http }
    }

    async fn resolve_public_addrs(
        &self,
        url: &url::Url,
        allow_private: bool,
    ) -> Result<Option<Vec<std::net::SocketAddr>>, String> {
        if allow_private {
            return Ok(None);
        }
        let Some(host) = url.host_str() else {
            return Err("Missing host in URL".to_string());
        };
        let port = url.port_or_known_default().unwrap_or(80);
        if let Ok(ip) = host.trim_matches(|c| c == '[' || c == ']').parse::<std::net::IpAddr>() {
            if is_private_ip(ip) {
                return Err(format!("Blocked private/loopback IP: {ip}"));
            }
            return Ok(Some(vec![std::net::SocketAddr::new(ip, port)]));
        }
        let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host, port))
            .await
            .map_err(|e| format!("DNS resolution failed for {host}: {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("No DNS addresses resolved for {host}"));
        }
        for addr in &addrs {
            if is_private_ip(addr.ip()) {
                return Err(format!(
                    "Blocked private/loopback IP {} resolved for {host}",
                    addr.ip()
                ));
            }
        }
        Ok(Some(addrs))
    }

    async fn safe_fetch(
        &self,
        raw_url: &str,
        allow_private: bool,
        accept: &str,
    ) -> Result<(Response, String), String> {
        let mut current = validate_url(raw_url, allow_private)?;
        for _ in 0..=MAX_REDIRECTS {
            let client = if let Some(addrs) = self.resolve_public_addrs(&current, allow_private).await? {
                if let Some(host) = current.host_str() {
                    Client::builder()
                        .redirect(Policy::none())
                        .timeout(Duration::from_secs(15))
                        .user_agent(USER_AGENT)
                        .resolve_to_addrs(host, &addrs)
                        .build()
                        .unwrap_or_else(|_| self.http.clone())
                } else {
                    self.http.clone()
                }
            } else {
                self.http.clone()
            };
            let res = client
                .get(current.as_str())
                .header("accept", accept)
                .send()
                .await
                .map_err(|e| format!("fetch error: {e}"))?;
            let status = res.status().as_u16();
            if (300..400).contains(&status) {
                if let Some(loc) = res.headers().get("location").and_then(|v| v.to_str().ok()) {
                    let next = current
                        .join(loc)
                        .map_err(|_| format!("Invalid redirect URL: {loc}"))?;
                    current = validate_url(next.as_str(), allow_private)?;
                    drop(res);
                    continue;
                }
            }
            return Ok((res, current.to_string()));
        }
        Err(format!("Too many redirects (>{MAX_REDIRECTS})"))
    }

    async fn read_text_limited(res: Response) -> Result<String, String> {
        let mut stream = res.bytes_stream();
        let mut buf: Vec<u8> = Vec::new();
        while let Some(chunk) = stream.next().await {
            let bytes = chunk.map_err(|e| format!("read error: {e}"))?;
            if buf.len() + bytes.len() > MAX_RAW_BYTES {
                let keep = MAX_RAW_BYTES.saturating_sub(buf.len());
                buf.extend_from_slice(&bytes[..keep]);
                break;
            }
            buf.extend_from_slice(&bytes);
        }
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }
}

#[async_trait]
impl WebClientPort for ReqwestWebClient {
    async fn fetch(&self, url: &str, max_chars: usize, allow_private: bool) -> String {
        let (res, final_url) = match self
            .safe_fetch(
                url,
                allow_private,
                "text/html, text/plain, application/json, application/xml;q=0.9, */*;q=0.1",
            )
            .await
        {
            Ok(pair) => pair,
            Err(e) => return format!("ERROR: {e}"),
        };

        if !res.status().is_success() {
            return format!(
                "ERROR: HTTP {} ({final_url})",
                res.status()
            );
        }

        let ct = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();
        let is_text = ct.is_empty()
            || ct.starts_with("text/")
            || ct.contains("json")
            || ct.contains("xml")
            || ct.contains("javascript");
        if !is_text {
            return format!("ERROR: Unsupported binary content-type \"{ct}\" at {final_url}");
        }

        let raw = match Self::read_text_limited(res).await {
            Ok(s) => s,
            Err(e) => return format!("ERROR: {e}"),
        };

        let trimmed = raw.trim_start();
        let looks_html = ct.contains("html")
            || trimmed.to_lowercase().starts_with("<!doctype html")
            || trimmed.to_lowercase().starts_with("<html");

        let (title, body) = if looks_html {
            html_to_text(&raw)
        } else {
            (String::new(), raw)
        };

        let char_count = body.chars().count();
        let clipped = if char_count > max_chars {
            let head: String = body.chars().take(max_chars).collect();
            format!("{head}\n[... truncated, {char_count} total chars]")
        } else if body.is_empty() {
            "(empty body)".to_string()
        } else {
            body
        };

        if title.is_empty() {
            format!("URL: {final_url}\n\n{clipped}")
        } else {
            format!("URL: {final_url}\nTitle: {title}\n\n{clipped}")
        }
    }

    async fn search(&self, query: &str, max_results: usize, allow_private: bool) -> String {
        let q = query.trim();
        if q.is_empty() {
            return "ERROR: query must not be empty".to_string();
        }
        let cap = max_results.clamp(1, 20);
        let encoded: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();

        let env_url = env::var("FEROX_SEARCH_URL").ok().filter(|s| !s.is_empty());
        let (target, allow_priv) = if let Some(base) = env_url {
            let u = if base.contains("{query}") {
                base.replace("{query}", &encoded)
            } else if base.contains('?') {
                format!("{base}&q={encoded}")
            } else {
                format!("{base}?q={encoded}")
            };
            (u, true)
        } else {
            (
                format!("https://html.duckduckgo.com/html/?q={encoded}"),
                allow_private,
            )
        };

        let (res, _) = match self
            .safe_fetch(&target, allow_priv, "application/json, text/html;q=0.9")
            .await
        {
            Ok(pair) => pair,
            Err(e) => return format!("ERROR: {e}"),
        };

        if !res.status().is_success() {
            return format!("ERROR: search HTTP {}", res.status());
        }

        let ct = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();
        let body = match Self::read_text_limited(res).await {
            Ok(s) => s,
            Err(e) => return format!("ERROR: {e}"),
        };

        let trimmed = body.trim();
        let items: Vec<SearchResultItem> = if ct.contains("json")
            || trimmed.starts_with('{')
            || trimmed.starts_with('[')
        {
            match serde_json::from_str::<Value>(trimmed) {
                Ok(data) => {
                    let arr = data
                        .as_array()
                        .or_else(|| data.get("results").and_then(|v| v.as_array()))
                        .or_else(|| data.get("items").and_then(|v| v.as_array()))
                        .cloned()
                        .unwrap_or_default();
                    arr.into_iter()
                        .take(cap)
                        .filter_map(|r| {
                            let url = r
                                .get("url")
                                .or_else(|| r.get("link"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_string();
                            if url.is_empty() {
                                return None;
                            }
                            let title = r
                                .get("title")
                                .or_else(|| r.get("name"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("(tanpa judul)")
                                .trim()
                                .to_string();
                            let snippet = r
                                .get("content")
                                .or_else(|| r.get("snippet"))
                                .or_else(|| r.get("description"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_string();
                            Some(SearchResultItem {
                                title,
                                url,
                                snippet,
                            })
                        })
                        .collect()
                }
                Err(_) => parse_duckduckgo_html(&body, cap),
            }
        } else {
            parse_duckduckgo_html(&body, cap)
        };

        if items.is_empty() {
            return format!("(no search results for \"{q}\")");
        }
        items
            .into_iter()
            .enumerate()
            .map(|(i, r)| {
                if r.snippet.is_empty() {
                    format!("{}. {}\n   {}", i + 1, r.title, r.url)
                } else {
                    format!("{}. {}\n   {}\n   {}", i + 1, r.title, r.url, r.snippet)
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}
