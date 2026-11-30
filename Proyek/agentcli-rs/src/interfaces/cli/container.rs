//! Composition Root — satu-satunya titik yang merakit adapter `infrastructure/` ke `application/`.

use crate::application::agent_session::{AgentSession, SessionPorts};
use crate::domain::ports::{CheckpointPort, LlmPort, McpGatewayPort};
use crate::infrastructure::config::providers::resolve_provider;
use crate::infrastructure::llm::openai_client::OpenAiClient;
use crate::infrastructure::mcp::stdio_mcp_manager::StdioMcpManager;
use crate::infrastructure::persistence::file_checkpoint_repo::FileCheckpointStore;
use crate::infrastructure::persistence::file_session_repo::FileSessionRepo;
use crate::infrastructure::skills::file_skill_repo::FileSkillRepo;
use crate::infrastructure::skills::project_context::FileProjectContext;
use crate::infrastructure::tools::fs_tools::StdFsTools;
use crate::infrastructure::tools::os_sandbox::OsShellRunner;
use crate::infrastructure::tools::web_client::ReqwestWebClient;
use crate::interfaces::cli::args::CliArgs;
use anyhow::Result;
use std::path::PathBuf;
use std::sync::Arc;

pub fn create_default_ports() -> SessionPorts {
    SessionPorts {
        sessions: Arc::new(FileSessionRepo),
        skills: Arc::new(FileSkillRepo),
        project_context: Arc::new(FileProjectContext),
        fs_tools: Arc::new(StdFsTools),
        shell: Arc::new(OsShellRunner),
        web: Arc::new(ReqwestWebClient::new()),
    }
}

pub fn create_llm_client(args: &CliArgs) -> Result<Arc<dyn LlmPort>> {
    let cfg = resolve_provider(
        &args.provider,
        args.model.as_deref(),
        args.api_key.as_deref(),
        args.base_url.as_deref(),
    )?;
    Ok(Arc::new(OpenAiClient::new(
        cfg.base_url,
        cfg.api_key,
        cfg.model,
    )))
}

pub async fn create_agent_session(
    client: Arc<dyn LlmPort>,
    cwd: PathBuf,
    sandbox: bool,
    enable_checkpoints: bool,
) -> AgentSession {
    let mcp: Box<dyn McpGatewayPort> = Box::new(StdioMcpManager::create(cwd.clone()).await);
    let checkpoints: Option<Box<dyn CheckpointPort>> = if enable_checkpoints {
        Some(Box::new(FileCheckpointStore::new("init")))
    } else {
        None
    };
    AgentSession::new(
        client,
        cwd,
        sandbox,
        create_default_ports(),
        checkpoints,
        Some(mcp),
    )
}
