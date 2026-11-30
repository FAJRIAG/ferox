//! Infrastructure Config — registri preset provider kompatibel OpenAI.

use anyhow::{anyhow, Result};
use std::env;

#[derive(Debug, Clone, Copy)]
pub struct ProviderPreset {
    pub name: &'static str,
    pub base_url: &'static str,
    pub env_key: Option<&'static str>,
    pub default_model: &'static str,
}

pub const PROVIDERS: &[ProviderPreset] = &[
    ProviderPreset {
        name: "openai",
        base_url: "https://api.openai.com/v1",
        env_key: Some("OPENAI_API_KEY"),
        default_model: "gpt-4o-mini",
    },
    ProviderPreset {
        name: "anthropic",
        base_url: "https://api.anthropic.com/v1",
        env_key: Some("ANTHROPIC_API_KEY"),
        default_model: "claude-sonnet-4-5",
    },
    ProviderPreset {
        name: "gemini",
        base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
        env_key: Some("GEMINI_API_KEY"),
        default_model: "gemini-2.5-flash",
    },
    ProviderPreset {
        name: "openrouter",
        base_url: "https://openrouter.ai/api/v1",
        env_key: Some("OPENROUTER_API_KEY"),
        default_model: "openai/gpt-4o-mini",
    },
    ProviderPreset {
        name: "fajriag",
        base_url: "https://router.fajriag.ai.id/v1",
        env_key: Some("OPENAI_API_KEY"),
        default_model: "tokenrouter/deepseek/deepseek-v4.1-flash-1017-free",
    },
    ProviderPreset {
        name: "groq",
        base_url: "https://api.groq.com/openai/v1",
        env_key: Some("GROQ_API_KEY"),
        default_model: "llama-3.3-70b-versatile",
    },
    ProviderPreset {
        name: "deepseek",
        base_url: "https://api.deepseek.com/v1",
        env_key: Some("DEEPSEEK_API_KEY"),
        default_model: "deepseek-chat",
    },
    ProviderPreset {
        name: "ollama",
        base_url: "http://localhost:11434/v1",
        env_key: None,
        default_model: "qwen2.5-coder:7b",
    },
    ProviderPreset {
        name: "lmstudio",
        base_url: "http://localhost:1234/v1",
        env_key: None,
        default_model: "local-model",
    },
];

#[derive(Debug, Clone)]
pub struct ResolvedProvider {
    pub name: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
}

pub fn known_provider_names() -> String {
    PROVIDERS
        .iter()
        .map(|p| p.name)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn resolve_provider(
    name: &str,
    model_override: Option<&str>,
    api_key_override: Option<&str>,
    base_url_override: Option<&str>,
) -> Result<ResolvedProvider> {
    let preset = PROVIDERS
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| {
            anyhow!(
                "Unknown provider \"{name}\". Known: {}",
                known_provider_names()
            )
        })?;

    let api_key = if let Some(k) = api_key_override {
        Some(k.to_string())
    } else if let Some(env_name) = preset.env_key {
        env::var(env_name).ok().filter(|v| !v.is_empty())
    } else {
        None
    };

    if let Some(env_name) = preset.env_key {
        if api_key.is_none() {
            return Err(anyhow!(
                "{env_name} not set. export {env_name}=... or use --api-key"
            ));
        }
    }

    Ok(ResolvedProvider {
        name: name.to_string(),
        base_url: base_url_override.unwrap_or(preset.base_url).to_string(),
        api_key,
        model: model_override.unwrap_or(preset.default_model).to_string(),
    })
}
