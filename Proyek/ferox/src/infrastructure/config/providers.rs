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
    let clean_opt = |opt: Option<&str>| {
        opt.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
    };
    let clean_key = api_key_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let clean_url = clean_opt(base_url_override);
    let clean_model = clean_opt(model_override);

    if name == "custom" {
        let base_url = clean_url
            .ok_or_else(|| anyhow!("Provider \"custom\" membutuhkan --base-url atau konfigurasi baseUrl"))?;
        let api_key = clean_key
            .or_else(|| env::var("FEROX_API_KEY").ok().filter(|v| !v.trim().is_empty()));
        let model = clean_model.unwrap_or_else(|| "gpt-4o-mini".to_string());
        return Ok(ResolvedProvider {
            name: "custom".to_string(),
            base_url,
            api_key,
            model,
        });
    }

    let preset = PROVIDERS
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| {
            anyhow!(
                "Unknown provider \"{name}\". Known: {}, custom",
                known_provider_names()
            )
        })?;

    let api_key = if clean_key.is_some() {
        clean_key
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
        base_url: clean_url.unwrap_or_else(|| preset.base_url.to_string()),
        api_key,
        model: clean_model.unwrap_or_else(|| preset.default_model.to_string()),
    })
}
