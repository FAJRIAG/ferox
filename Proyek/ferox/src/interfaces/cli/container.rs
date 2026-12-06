//! Composition Root — satu-satunya titik yang merakit adapter `infrastructure/` ke `application/`.

use crate::application::agent_session::{AgentSession, SessionPorts};
use crate::domain::ports::{
    ConfigStorePort, LlmPort, McpGatewayPort, SharedCheckpoints, UpdaterPort, UserPreferences,
};
use crate::infrastructure::config::file_config_store::FileConfigStore;
use crate::infrastructure::config::providers::resolve_provider;
use crate::infrastructure::llm::factory::PrefsLlmFactory;
use crate::infrastructure::llm::openai_client::OpenAiClient;
use crate::infrastructure::mcp::stdio_mcp_manager::StdioMcpManager;
use crate::infrastructure::persistence::file_checkpoint_repo::FileCheckpointStore;
use crate::infrastructure::persistence::git_checkpoint_repo::GitCheckpointStore;
use crate::infrastructure::persistence::file_session_repo::FileSessionRepo;
use crate::infrastructure::skills::file_skill_repo::FileSkillRepo;
use crate::infrastructure::skills::project_context::FileProjectContext;
use crate::infrastructure::skills::skills_sh_registry::SkillsShRegistry;
use crate::infrastructure::tools::fs_tools::StdFsTools;
use crate::infrastructure::tools::git_worktree::GitWorktree;
use crate::infrastructure::tools::os_sandbox::OsShellRunner;
use crate::infrastructure::tools::web_client::ReqwestWebClient;
use crate::infrastructure::updater::github_updater::GithubUpdater;
use crate::interfaces::cli::args::CliArgs;
use anyhow::Result;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

/// Root repo git bila `cwd` berada di dalam work tree git; `None` bila bukan.
fn git_repo_root(cwd: &std::path::Path) -> Option<PathBuf> {
    let out = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let root = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if root.is_empty() {
        None
    } else {
        Some(PathBuf::from(root))
    }
}

pub fn create_default_ports() -> SessionPorts {
    SessionPorts {
        sessions: Arc::new(FileSessionRepo),
        skills: Arc::new(FileSkillRepo),
        skill_registry: Arc::new(SkillsShRegistry::new()),
        project_context: Arc::new(FileProjectContext),
        fs_tools: Arc::new(StdFsTools),
        shell: Arc::new(OsShellRunner),
        web: Arc::new(ReqwestWebClient::new()),
        config: Arc::new(FileConfigStore),
        updater: Arc::new(GithubUpdater::new()),
        worktrees: Arc::new(GitWorktree),
        llm_factory: Arc::new(PrefsLlmFactory),
    }
}

pub fn create_updater() -> Arc<dyn UpdaterPort> {
    Arc::new(GithubUpdater::new())
}

pub fn load_user_preferences() -> UserPreferences {
    FileConfigStore.load_preferences()
}

pub fn save_user_preferences(prefs: &UserPreferences) {
    FileConfigStore.save_preferences(prefs);
}

pub fn reset_all_config() -> Result<()> {
    FileConfigStore.reset_all()
}

pub fn create_llm_client(args: &CliArgs, prefs: &UserPreferences) -> Result<Arc<dyn LlmPort>> {
    let provider_name = if let Some(ref p) = args.provider {
        p.as_str()
    } else if args.base_url.is_some() {
        "custom"
    } else if let Some(ref p) = prefs.provider {
        p.as_str()
    } else if prefs.base_url.is_some() {
        "custom"
    } else {
        return Err(anyhow::anyhow!(
            "Belum ada provider terkonfigurasi. Jalankan `ferox --setup` atau gunakan `--provider` / `--base-url`."
        ));
    };

    let same_provider = match (args.provider.as_deref(), args.base_url.as_deref()) {
        (Some(p), _) => prefs.provider.as_deref() == Some(p),
        (None, Some(_)) => false,
        (None, None) => true,
    };

    // Pakai saved model / base_url / api_key hanya bila provider tidak diubah lewat flag eksplisit yang berbeda
    let saved_model = if args.model.is_some() || !same_provider {
        None
    } else {
        prefs.model.as_deref()
    };
    let saved_base_url = if args.base_url.is_some() || !same_provider {
        None
    } else {
        prefs.base_url.as_deref()
    };
    let saved_api_key = if args.api_key.is_some() || !same_provider {
        None
    } else {
        prefs.api_key.as_deref()
    };

    let cfg = resolve_provider(
        provider_name,
        args.model.as_deref().or(saved_model),
        args.api_key.as_deref().or(saved_api_key),
        args.base_url.as_deref().or(saved_base_url),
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
    let checkpoints: Option<SharedCheckpoints> = if enable_checkpoints {
        Some(match git_repo_root(&cwd) {
            // Di dalam repo git → checkpoint via hidden refs `refs/ferox/<session>`;
            // di luar repo → backend file JSON klasik.
            Some(repo) => Arc::new(Mutex::new(GitCheckpointStore::new("init", repo))),
            None => Arc::new(Mutex::new(FileCheckpointStore::new("init"))),
        })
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
