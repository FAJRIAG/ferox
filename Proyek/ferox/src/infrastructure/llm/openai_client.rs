//! Infrastructure LLM Adapter — klien OpenAI-compatible universal (`reqwest` + SSE).
//!
//! Mendukung:
//!   - Non-streaming JSON toleran noise trailing (`data: [DONE]` dll.) + error 200 OK
//!   - Streaming SSE (`delta.content`, `delta.reasoning_content`/`delta.reasoning`, `delta.tool_calls`, `evt.usage`, `evt.error`)
//!   - Listing & filter `/models`

use crate::domain::conversation::message::{ChatMessage, ToolCall, ToolFunction};
use crate::domain::conversation::usage::{estimate_messages_tokens, UsageRecord};
use crate::domain::ports::{EventCallback, LlmPort, TurnEvent};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::RwLock;
use std::time::Duration;

const MAX_HTTP_RETRIES: usize = 3;

fn is_retryable_status(code: u16) -> bool {
    matches!(code, 408 | 429 | 500 | 502 | 503 | 504)
}

fn retry_delay(attempt: usize, retry_after_secs: Option<u64>) -> Duration {
    if let Some(secs) = retry_after_secs {
        return Duration::from_secs(secs.clamp(1, 15));
    }
    let base_ms: u64 = std::env::var("FEROX_RETRY_BASE_MS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(450);
    let mult = 1u64 << attempt.min(3);
    Duration::from_millis((base_ms.saturating_mul(mult)).min(8_000))
}

pub struct OpenAiClient {
    http: Client,
    base_url: String,
    /// Unix ms reset limit usage dari header `Retry-After`/`X-RateLimit-Reset`
    /// pada respons 429 terakhir (auto-resume).
    limit_reset: RwLock<Option<i64>>,
    api_key: Option<String>,
    model: RwLock<String>,
}

impl OpenAiClient {
    pub fn new(base_url: String, api_key: Option<String>, model: String) -> Self {
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
            limit_reset: RwLock::new(None),
            model: RwLock::new(model),
        }
    }

    /// Catat reset limit usage terbaru (dipanggil saat respons 429).
    fn note_limit_reset(&self, reset_at_ms: i64) {
        if let Ok(mut g) = self.limit_reset.write() {
            *g = Some(reset_at_ms);
        }
    }

    fn build_request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut req = self
            .http
            .request(method, format!("{}{}", self.base_url, path))
            .header("content-type", "application/json");
        if let Some(ref key) = self.api_key {
            req = req.header("authorization", format!("Bearer {key}"));
        }
        req
    }

    pub fn parse_chat_payload(text: &str) -> Result<(ChatMessage, Option<String>, Option<UsageRecord>)> {
        let Some(start) = text.find('{') else {
            let clip: String = text.chars().take(300).collect();
            return Err(anyhow!("LLM API non-JSON response: {clip}"));
        };
        let slice = &text[start..];
        let data: Value = match serde_json::from_str(slice) {
            Ok(v) => v,
            Err(_) => {
                // Jalur lambat: router menyisipkan noise SSE di belakang objek JSON top-level.
                let mut depth = 0i32;
                let mut in_str = false;
                let mut esc = false;
                let mut end_idx = None;
                for (i, c) in slice.char_indices() {
                    if esc {
                        esc = false;
                        continue;
                    }
                    if c == '\\' {
                        esc = true;
                        continue;
                    }
                    if c == '"' {
                        in_str = !in_str;
                    } else if !in_str && c == '{' {
                        depth += 1;
                    } else if !in_str && c == '}' {
                        depth -= 1;
                        if depth == 0 {
                            end_idx = Some(i + 1);
                            break;
                        }
                    }
                }
                let end = end_idx.ok_or_else(|| {
                    let clip: String = text.chars().take(300).collect();
                    anyhow!("LLM API unparseable response: {clip}")
                })?;
                serde_json::from_str(&slice[..end])?
            }
        };

        if let Some(err) = data.get("error") {
            let detail = err
                .get("message")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| err.to_string());
            return Err(anyhow!("LLM API error: {detail}"));
        }

        let msg_val = data
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .ok_or_else(|| {
                let clip: String = text.chars().take(300).collect();
                anyhow!("LLM API response missing choices: {clip}")
            })?;

        let reasoning = msg_val
            .get("reasoning_content")
            .or_else(|| msg_val.get("reasoning"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let msg: ChatMessage = serde_json::from_value(msg_val.clone())?;
        let usage = parse_raw_usage(data.get("usage"));
        Ok((msg, reasoning, usage))
    }
}

fn parse_raw_usage(v: Option<&Value>) -> Option<UsageRecord> {
    let obj = v?.as_object()?;
    let p = obj.get("prompt_tokens").and_then(|x| x.as_u64());
    let c = obj.get("completion_tokens").and_then(|x| x.as_u64());
    if p.is_none() && c.is_none() {
        return None;
    }
    let prompt_tokens = p.unwrap_or(0);
    let completion_tokens = c.unwrap_or(0);
    let total_tokens = obj
        .get("total_tokens")
        .and_then(|x| x.as_u64())
        .unwrap_or(prompt_tokens + completion_tokens);
    Some(UsageRecord {
        prompt_tokens,
        completion_tokens,
        total_tokens,
        estimated: false,
    })
}

fn finalize_usage(
    raw: Option<UsageRecord>,
    messages: &[ChatMessage],
    reply: &ChatMessage,
) -> UsageRecord {
    if let Some(u) = raw {
        return u;
    }
    let p = estimate_messages_tokens(messages);
    let c = estimate_messages_tokens(std::slice::from_ref(reply));
    UsageRecord {
        prompt_tokens: p,
        completion_tokens: c,
        total_tokens: p + c,
        estimated: true,
    }
}

#[async_trait]
impl LlmPort for OpenAiClient {
    fn base_url(&self) -> &str {
        &self.base_url
    }

    fn model(&self) -> String {
        self.model.read().unwrap().clone()
    }

    fn set_model(&self, model: String) {
        *self.model.write().unwrap() = model;
    }

    fn last_usage_limit_reset(&self) -> Option<i64> {
        *self.limit_reset.read().unwrap()
    }

    async fn chat(
        &self,
        messages: &[ChatMessage],
        tools: Option<&[Value]>,
        stream: bool,
        mut on_event: Option<EventCallback<'_>>,
    ) -> Result<(ChatMessage, UsageRecord)> {
        let mut body = json!({
            "model": self.model(),
            "messages": messages,
            "temperature": 0.4
        });
        if let Some(t) = tools.filter(|t| !t.is_empty()) {
            body["tools"] = Value::Array(t.to_vec());
        }
        if stream {
            body["stream"] = Value::Bool(true);
        }

        // Kirim request dengan auto-retry + exponential backoff untuk 429/5xx/error jaringan
        let res = {
            let mut attempt = 0usize;
            loop {
                // Time-to-first-byte dibatasi: connect_timeout hanya mencakup TCP connect,
                // tanpa ini header + stall body bikin turn menggantung selamanya.
                match tokio::time::timeout(
                    Duration::from_secs(120),
                    self.build_request(reqwest::Method::POST, "/chat/completions")
                        .json(&body)
                        .send(),
                )
                .await
                {
                    Ok(Ok(resp)) if resp.status().is_success() => break resp,
                    Ok(Ok(resp)) => {
                        let status = resp.status().as_u16();
                        let retry_after = resp
                            .headers()
                            .get(reqwest::header::RETRY_AFTER)
                            .and_then(|v| v.to_str().ok())
                            .and_then(|s| s.trim().parse::<u64>().ok());
                        let rate_limit_reset = resp
                            .headers()
                            .get("x-ratelimit-reset")
                            .and_then(|v| v.to_str().ok())
                            .and_then(|s| s.trim().parse::<i64>().ok());
                        if status == 429 {
                            let now_ms = chrono::Utc::now().timestamp_millis();
                            if let Some(ra) = retry_after {
                                self.note_limit_reset(now_ms + (ra as i64) * 1000);
                            } else if let Some(mut reset) = rate_limit_reset {
                                // Header ini kadang detik, kadang ms — normalisasi.
                                if reset < 10_000_000_000 {
                                    reset *= 1000;
                                }
                                self.note_limit_reset(reset);
                            }
                        }
                        // Body error-path juga dibatasi — proxy yang stall body
                        // tidak boleh menggantung loop retry.
                        let text = match tokio::time::timeout(Duration::from_secs(30), resp.text()).await {
                            Ok(text) => text.unwrap_or_default(),
                            Err(_) => String::new(),
                        };
                        if is_retryable_status(status) && attempt < MAX_HTTP_RETRIES {
                            let wait = retry_delay(attempt, retry_after);
                            attempt += 1;
                            if let Some(cb) = on_event.as_mut() {
                                cb(TurnEvent::Status(format!(
                                    "API {status} — mencoba ulang ({attempt}/{MAX_HTTP_RETRIES}) dalam {:.1}s…",
                                    wait.as_secs_f64()
                                )));
                            }
                            tokio::time::sleep(wait).await;
                            continue;
                        }
                        let clip: String = text.chars().take(500).collect();
                        return Err(anyhow!("LLM API {status}: {clip}"));
                    }
                    Ok(Err(err)) => {
                        if attempt < MAX_HTTP_RETRIES && (err.is_connect() || err.is_timeout() || err.is_request()) {
                            let wait = retry_delay(attempt, None);
                            attempt += 1;
                            if let Some(cb) = on_event.as_mut() {
                                cb(TurnEvent::Status(format!(
                                    "Koneksi terganggu — mencoba ulang ({attempt}/{MAX_HTTP_RETRIES}) dalam {:.1}s…",
                                    wait.as_secs_f64()
                                )));
                            }
                            tokio::time::sleep(wait).await;
                            continue;
                        }
                        return Err(err.into());
                    }
                    Err(_) => {
                        if attempt < MAX_HTTP_RETRIES {
                            let wait = retry_delay(attempt, None);
                            attempt += 1;
                            if let Some(cb) = on_event.as_mut() {
                                cb(TurnEvent::Status(format!(
                                    "Tidak ada respons server (>120s) — mencoba ulang ({attempt}/{MAX_HTTP_RETRIES}) dalam {:.1}s…",
                                    wait.as_secs_f64()
                                )));
                            }
                            tokio::time::sleep(wait).await;
                            continue;
                        }
                        return Err(anyhow!("LLM API time-to-first-byte timeout (>120s)"));
                    }
                }
            }
        };

        if !stream {
            let text = tokio::time::timeout(Duration::from_secs(180), res.text())
                .await
                .map_err(|_| anyhow!("LLM API response timeout (>180s)"))??;
            let (msg, reasoning, raw_usage) = Self::parse_chat_payload(&text)?;
            if let Some(r) = reasoning {
                if let Some(cb) = on_event.as_mut() {
                    cb(TurnEvent::ReasoningDelta(r));
                }
            }
            let usage = finalize_usage(raw_usage, messages, &msg);
            return Ok((msg, usage));
        }

        // Jalur streaming SSE
        let mut byte_stream = res.bytes_stream();
        let mut raw_buf: Vec<u8> = Vec::new();
        let mut pending_sse_json = String::new();
        let mut plain_body_sample = String::new();
        let mut saw_sse_data = false;
        let mut content_parts = String::new();
        let mut tcalls: Vec<Option<ToolCall>> = Vec::new();
        let mut stream_usage: Option<UsageRecord> = None;

        let mut process_json = |payload: &str, cb: &mut Option<EventCallback<'_>>| -> Result<bool> {
            let Ok(evt) = serde_json::from_str::<Value>(payload) else {
                return Ok(false);
            };
            if let Some(err) = evt.get("error") {
                let detail = err
                    .get("message")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| err.to_string());
                return Err(anyhow!("LLM API stream error: {detail}"));
            }
            if let Some(u) = parse_raw_usage(evt.get("usage")) {
                stream_usage = Some(u);
            }
            let Some(delta) = evt
                .get("choices")
                .and_then(|c| c.get(0))
                .and_then(|c| c.get("delta"))
            else {
                return Ok(true);
            };
            if let Some(r) = delta
                .get("reasoning_content")
                .or_else(|| delta.get("reasoning"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                if let Some(f) = cb.as_mut() {
                    f(TurnEvent::ReasoningDelta(r.to_string()));
                }
            }
            if let Some(c) = delta.get("content").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                content_parts.push_str(c);
                if let Some(f) = cb.as_mut() {
                    f(TurnEvent::ContentDelta(c.to_string()));
                }
            }
            if let Some(arr) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                for d in arr {
                    let raw_id = d.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let raw_name = d
                        .get("function")
                        .and_then(|f| f.get("name"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let idx = match d.get("index").and_then(|v| v.as_u64()) {
                        Some(n) => {
                            if n > 128 {
                                continue;
                            }
                            n as usize
                        }
                        None => {
                            if tcalls.is_empty() {
                                tcalls.len()
                            } else if !raw_id.is_empty() {
                                // Provider yang mengirim ulang `id` pada setiap delta
                                // harus melanjutkan call yang sama, bukan membuat baru.
                                match tcalls.iter().position(|t| {
                                    t.as_ref()
                                        .is_some_and(|tc| !tc.id.is_empty() && tc.id == raw_id)
                                }) {
                                    Some(pos) => pos,
                                    None => tcalls.len(),
                                }
                            } else if !raw_name.is_empty() {
                                // Nama terfragmentasi ("run" + "_bash") melanjutkan call
                                // terakhir selama ia belum menerima argumen.
                                match tcalls.last() {
                                    Some(Some(tc)) if tc.function.arguments.is_empty() => {
                                        tcalls.len() - 1
                                    }
                                    _ => tcalls.len(),
                                }
                            } else {
                                tcalls.len() - 1
                            }
                        }
                    };
                    if idx >= tcalls.len() {
                        tcalls.resize(idx + 1, None);
                    }
                    let tc = tcalls[idx].get_or_insert_with(|| ToolCall {
                        id: String::new(),
                        call_type: "function".to_string(),
                        function: ToolFunction {
                            name: String::new(),
                            arguments: String::new(),
                        },
                    });
                    if !raw_id.is_empty() {
                        tc.id = raw_id.to_string();
                    }
                    if let Some(func) = d.get("function") {
                        if !raw_name.is_empty() {
                            tc.function.name.push_str(raw_name);
                        }
                        if let Some(args) = func.get("arguments").and_then(|v| v.as_str()) {
                            tc.function.arguments.push_str(args);
                        }
                    }
                    if !tc.function.name.is_empty() {
                        if let Some(f) = cb.as_mut() {
                            f(TurnEvent::ToolCallDelta {
                                index: idx,
                                name: tc.function.name.clone(),
                                arg_bytes: tc.function.arguments.len(),
                            });
                        }
                    }
                }
            }
            Ok(true)
        };

        let mut process_line = |raw_line: &str, cb: &mut Option<EventCallback<'_>>| -> Result<()> {
            let line = raw_line.trim();
            if line.is_empty() {
                if !pending_sse_json.is_empty() {
                    let buffered = std::mem::take(&mut pending_sse_json);
                    let _ = process_json(&buffered, cb)?;
                }
                return Ok(());
            }
            let Some(rest) = line.strip_prefix("data:") else {
                if !saw_sse_data && plain_body_sample.len() < 32 * 1024 {
                    plain_body_sample.push_str(line);
                }
                return Ok(());
            };
            saw_sse_data = true;
            let payload = rest.trim();
            if payload.is_empty() || payload == "[DONE]" {
                pending_sse_json.clear();
                return Ok(());
            }
            if pending_sse_json.is_empty() {
                if !process_json(payload, cb)? {
                    pending_sse_json.push_str(payload);
                }
            } else {
                pending_sse_json.push('\n');
                pending_sse_json.push_str(payload);
                if pending_sse_json.len() > 4 * 1024 * 1024
                    || process_json(&pending_sse_json, cb)?
                {
                    pending_sse_json.clear();
                }
            }
            Ok(())
        };

        loop {
            let chunk_opt = tokio::time::timeout(Duration::from_secs(90), byte_stream.next())
                .await
                .map_err(|_| anyhow!("LLM API stream idle timeout (>90s tanpa data)"))?;
            let Some(chunk) = chunk_opt else { break; };
            let bytes = chunk?;
            raw_buf.extend_from_slice(&bytes);
            if raw_buf.len() > 8 * 1024 * 1024 {
                return Err(anyhow!("LLM API stream buffer melebihi 8MB"));
            }
            while let Some(pos) = raw_buf.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = raw_buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line_bytes);
                process_line(&line, &mut on_event)?;
            }
        }
        if !raw_buf.is_empty() {
            let tail = String::from_utf8_lossy(&raw_buf);
            process_line(&tail, &mut on_event)?;
        }
        if !pending_sse_json.is_empty() {
            let buffered = std::mem::take(&mut pending_sse_json);
            let _ = process_json(&buffered, &mut on_event)?;
        }
        if !saw_sse_data && !plain_body_sample.trim().is_empty() {
            if let Ok((msg, reasoning, raw_usage)) = Self::parse_chat_payload(&plain_body_sample) {
                if let Some(r) = reasoning {
                    if let Some(f) = on_event.as_mut() {
                        f(TurnEvent::ReasoningDelta(r));
                    }
                }
                let usage = finalize_usage(raw_usage, messages, &msg);
                return Ok((msg, usage));
            } else if let Err(e) = Self::parse_chat_payload(&plain_body_sample) {
                if content_parts.is_empty() && tcalls.is_empty() {
                    return Err(e);
                }
            }
        }

        let compact_calls: Vec<ToolCall> = tcalls
            .into_iter()
            .flatten()
            .filter(|tc| !tc.function.name.is_empty())
            .collect();

        let msg = ChatMessage::assistant(
            if content_parts.is_empty() {
                None
            } else {
                Some(content_parts)
            },
            if compact_calls.is_empty() {
                None
            } else {
                Some(compact_calls)
            },
        );
        let usage = finalize_usage(stream_usage, messages, &msg);
        Ok((msg, usage))
    }

    async fn fetch_models(&self, filter: Option<&str>) -> Result<Vec<String>> {
        let res = tokio::time::timeout(
            Duration::from_secs(30),
            self.build_request(reqwest::Method::GET, "/models").send(),
        )
        .await
        .map_err(|_| anyhow!("GET /models timeout (>30s)"))??;
        if !res.status().is_success() {
            return Err(anyhow!(
                "GET /models {}: (provider mungkin tidak mendukung listing model)",
                res.status().as_u16()
            ));
        }
        let data: Value = tokio::time::timeout(Duration::from_secs(30), res.json())
            .await
            .map_err(|_| anyhow!("GET /models response timeout (>30s)"))??;
        let items = if let Some(arr) = data.as_array() {
            arr
        } else if let Some(arr) = data.get("data").and_then(|v| v.as_array()) {
            arr
        } else {
            return Err(anyhow!("Unexpected /models response shape"));
        };

        let filter_lc = filter.map(|s| s.to_lowercase());
        let mut unique = BTreeSet::new();
        for item in items {
            if let Some(id) = item.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                if let Some(ref f) = filter_lc {
                    if !id.to_lowercase().contains(f) {
                        continue;
                    }
                }
                unique.insert(id.to_string());
            }
        }
        Ok(unique.into_iter().collect())
    }
}
