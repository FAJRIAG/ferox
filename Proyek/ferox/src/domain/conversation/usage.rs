//! Domain Usage — kalkulasi token, estimasi biaya USD, dan pelacak akumulasi sesi.

use crate::domain::conversation::message::ChatMessage;

/// Tarif kasar USD per 1 juta token: `(pattern, input_per_1m, output_per_1m)`.
const MODEL_RATES: &[(&str, f64, f64)] = &[
    ("-free", 0.0, 0.0),
    (":free", 0.0, 0.0),
    ("gpt-4o-mini", 0.15, 0.60),
    ("gpt-4o", 2.50, 10.00),
    ("gpt-4.1-mini", 0.40, 1.60),
    ("gpt-4.1-nano", 0.10, 0.40),
    ("gpt-4.1", 2.00, 8.00),
    ("claude-opus", 15.00, 75.00),
    ("claude-sonnet", 3.00, 15.00),
    ("claude-haiku", 0.80, 4.00),
    ("gemini-2.5-pro", 1.25, 10.00),
    ("gemini-2.5-flash", 0.15, 0.60),
    ("deepseek-reasoner", 0.55, 2.19),
    ("deepseek-chat", 0.27, 1.10),
    ("llama-3.3-70b", 0.59, 0.79),
];

/// Kapasitas context window (token) berdasarkan keluarga model.
const MODEL_WINDOWS: &[(&str, u64)] = &[
    ("gemini-2.5", 1_000_000),
    ("gemini-2.0", 1_000_000),
    ("gemini-1.5", 1_000_000),
    ("gpt-4.1", 1_000_000),
    ("claude-", 200_000),
    ("gpt-4o", 128_000),
    ("deepseek", 128_000),
    ("llama-3.3", 128_000),
    ("qwen", 128_000),
];

pub const DEFAULT_CONTEXT_WINDOW: u64 = 128_000;

fn matches_word_prefix(lower: &str, token: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = lower[start..].find(token) {
        let abs = start + pos;
        let left_ok = abs == 0
            || matches!(lower.as_bytes()[abs - 1], b'/' | b'-' | b'_' | b':');
        let right = abs + token.len();
        let right_ok = right == lower.len()
            || matches!(lower.as_bytes()[right], b'-' | b'_' | b':' | b'.');
        if left_ok && right_ok {
            return true;
        }
        start = abs + token.len();
    }
    false
}

pub fn estimate_context_window(model: &str) -> u64 {
    let lower = model.to_lowercase();
    for (pat, win) in MODEL_WINDOWS {
        if lower.contains(pat) {
            return *win;
        }
    }
    if matches_word_prefix(&lower, "o3")
        || matches_word_prefix(&lower, "o4")
        || matches_word_prefix(&lower, "o4-mini")
        || matches_word_prefix(&lower, "o3-mini")
    {
        return 200_000;
    }
    DEFAULT_CONTEXT_WINDOW
}

/// Mengembalikan `(estimasi_token_konteks, kapasitas_window, persen_0_sampai_100)`.
pub fn context_pressure(messages: &[ChatMessage], model: &str) -> (u64, u64, u8) {
    let used = estimate_messages_tokens(messages);
    let win = estimate_context_window(model).max(1);
    let pct = ((used.saturating_mul(100)) / win).min(100) as u8;
    (used, win, pct)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct UsageRecord {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub estimated: bool,
}

pub fn estimate_text_tokens(text: &str) -> u64 {
    if text.is_empty() {
        return 0;
    }
    text.chars().count().div_ceil(4) as u64
}

pub fn estimate_messages_tokens(messages: &[ChatMessage]) -> u64 {
    let mut total = 0u64;
    for m in messages {
        total += 4;
        if let Some(c) = &m.content {
            total += estimate_text_tokens(c);
        }
        if let Some(calls) = &m.tool_calls {
            if let Ok(s) = serde_json::to_string(calls) {
                total += estimate_text_tokens(&s);
            }
        }
    }
    total
}

pub fn estimate_cost(model: &str, prompt_tokens: u64, completion_tokens: u64) -> Option<f64> {
    let lower = model.to_lowercase();
    for (pat, inp, out) in MODEL_RATES {
        if lower.contains(pat) {
            return Some((prompt_tokens as f64 * inp + completion_tokens as f64 * out) / 1_000_000.0);
        }
    }
    None
}

pub fn format_token_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

fn format_usd(usd: f64) -> String {
    if usd == 0.0 {
        "$0.00".to_string()
    } else if usd < 0.0001 {
        "<$0.0001".to_string()
    } else if usd < 0.01 {
        format!("${usd:.4}")
    } else {
        format!("${usd:.3}")
    }
}

#[derive(Debug, Clone, Default)]
pub struct UsageTracker {
    pub requests: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub cost_usd: f64,
    pub has_cost: bool,
    pub has_unpriced: bool,
    pub has_estimated: bool,
}

impl UsageTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn record(&mut self, usage: UsageRecord, model: &str) {
        let total = if usage.total_tokens > 0 {
            usage.total_tokens
        } else {
            usage.prompt_tokens + usage.completion_tokens
        };
        self.requests += 1;
        self.prompt_tokens += usage.prompt_tokens;
        self.completion_tokens += usage.completion_tokens;
        self.total_tokens += total;
        if usage.estimated {
            self.has_estimated = true;
        }
        if let Some(cost) = estimate_cost(model, usage.prompt_tokens, usage.completion_tokens) {
            self.cost_usd += cost;
            self.has_cost = true;
        } else {
            self.has_unpriced = true;
        }
    }

    pub fn format_summary(&self, messages: &[ChatMessage], model: &str) -> String {
        let (ctx_tokens, ctx_win, ctx_pct) = context_pressure(messages, model);
        let est_mark = if self.has_estimated { " (estimasi)" } else { "" };
        let cost_str = if self.has_cost && self.has_unpriced {
            format!("{} (+ model kustom)", format_usd(self.cost_usd))
        } else if self.has_cost {
            format_usd(self.cost_usd)
        } else if self.requests == 0 {
            "$0.00".to_string()
        } else {
            "tidak diketahui (model kustom)".to_string()
        };
        [
            format!("model        : {model}"),
            format!("request      : {}", self.requests),
            format!(
                "token masuk  : {} ({}){}",
                format_token_count(self.prompt_tokens),
                self.prompt_tokens,
                est_mark
            ),
            format!(
                "token keluar : {} ({}){}",
                format_token_count(self.completion_tokens),
                self.completion_tokens,
                est_mark
            ),
            format!(
                "total token  : {} ({}){}",
                format_token_count(self.total_tokens),
                self.total_tokens,
                est_mark
            ),
            format!(
                "konteks aktif: ~{} / {} ({ctx_pct}%, {} pesan)",
                format_token_count(ctx_tokens),
                format_token_count(ctx_win),
                messages.len()
            ),
            format!("estimasi $   : {cost_str}"),
        ]
        .join("\n")
    }

    pub fn format_footer(&self, messages: &[ChatMessage]) -> String {
        let tok = if self.total_tokens > 0 {
            format!(
                "{}{} tok",
                if self.has_estimated { "~" } else { "" },
                format_token_count(self.total_tokens)
            )
        } else {
            format!("~{} ctx", format_token_count(estimate_messages_tokens(messages)))
        };
        if self.has_cost {
            format!("{tok} · {}", format_usd(self.cost_usd))
        } else {
            tok
        }
    }
}
