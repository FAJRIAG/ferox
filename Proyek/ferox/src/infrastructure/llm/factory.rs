//! Infrastructure LLM — pabrik client untuk delegate_task (provider/model per subagent).

use crate::domain::ports::{ConfigStorePort, LlmFactoryPort, LlmPort};use crate::infrastructure::config::file_config_store::FileConfigStore;
use crate::infrastructure::config::providers::resolve_provider;
use crate::infrastructure::llm::openai_client::OpenAiClient;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use std::sync::Arc;

/// Membangun `LlmPort` baru dari preferensi tersimpan + override argumen.
pub struct PrefsLlmFactory;

#[async_trait]
impl LlmFactoryPort for PrefsLlmFactory {
    async fn create(
        &self,
        provider: Option<String>,
        model: Option<String>,
    ) -> Result<Arc<dyn LlmPort>> {
        let prefs = FileConfigStore.load_preferences();
        let provider_name = provider
            .as_deref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .or(prefs.provider.as_deref())
            .ok_or_else(|| {
                anyhow!("provider tidak diketahui — jalankan `ferox --setup` atau sebutkan argumen `provider`")
            })?;
        // base_url & api_key tersimpan hanya berlaku untuk provider yang sama.
        let same_provider = provider.as_deref().is_none()
            || provider.as_deref() == prefs.provider.as_deref();
        let saved_base_url = if same_provider {
            prefs.base_url.as_deref()
        } else {
            None
        };
        let saved_api_key = if same_provider {
            prefs.api_key.as_deref()
        } else {
            None
        };
        let cfg = resolve_provider(
            provider_name,
            model.as_deref().or(prefs.model.as_deref()),
            saved_api_key,
            saved_base_url,
        )?;
        Ok(Arc::new(OpenAiClient::new(
            cfg.base_url,
            cfg.api_key,
            cfg.model,
        )))
    }
}
