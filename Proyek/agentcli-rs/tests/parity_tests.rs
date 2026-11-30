//! Integration & unit tests untuk seluruh 4 lapisan DDD `agentcli-rs`.

use agentcli::application::agent_session::{AgentSession, SessionPorts};
use agentcli::application::run_turn::run_turn;
use agentcli::application::slash_commands::{dispatch_slash_command, SlashAction, Surface};
use agentcli::domain::conversation::message::{
    messages_to_blocks, rollback_failed_turn, ChatMessage, ToolCall, ToolFunction,
};
use agentcli::domain::conversation::session::{create_session_id, validate_session_id};
use agentcli::domain::conversation::usage::{estimate_cost, UsageRecord, UsageTracker};
use agentcli::domain::policy::diff::diff_text;
use agentcli::domain::policy::glob::glob_to_regex;
use agentcli::domain::policy::html::{html_to_text, parse_duckduckgo_html};
use agentcli::domain::policy::security::{
    check_sandbox_policy, is_private_host, is_risky_command, sanitized_env, validate_url,
};
use agentcli::domain::ports::{
    CheckpointPort, EventCallback, FsToolsPort, LlmPort, ProjectContextPort, SessionRepoPort,
    ShellRunnerPort, SkillRepoPort, TurnEvent, WebClientPort,
};
use agentcli::domain::skill::parse_frontmatter;
use agentcli::infrastructure::llm::openai_client::OpenAiClient;
use agentcli::infrastructure::persistence::file_checkpoint_repo::FileCheckpointStore;
use agentcli::infrastructure::tools::fs_tools::StdFsTools;
use agentcli::infrastructure::tools::os_sandbox::{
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
    let tmp = std::env::temp_dir().join(format!("agentcli-rs-fs-{}", create_session_id()));
    fs::create_dir_all(&tmp).unwrap();
    let fs_tools = StdFsTools;

    let mut always_yes = |_: String| Box::pin(async { true }) as std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>;

    // write_file nested dir
    let w = fs_tools
        .write_file(
            &json!({"path": "a/b/demo.js", "content": "const x = \"100\";\n"}),
            &tmp,
            &mut always_yes,
            None,
        )
        .await
        .unwrap();
    assert!(w.starts_with("wrote a/b/demo.js"));

    // edit_file preserves $&, $$, $1, $' literally & rejects empty old_string
    let bad = fs_tools
        .edit_file(
            &json!({"path": "a/b/demo.js", "old_string": "", "new_string": "x"}),
            &tmp,
            &mut always_yes,
            None,
        )
        .await
        .unwrap();
    assert!(bad.contains("ERROR: old_string must be a non-empty string"));

    // Checkpoint snapshot before edit
    let mut cp = FileCheckpointStore::new(&create_session_id());
    let mut convo = vec![ChatMessage::system("sys")];
    cp.begin_turn("edit demo", convo.len());
    convo.push(ChatMessage::user("edit"));
    let mut capture = |p: &Path| cp.capture_file(p);
    fs_tools
        .edit_file(
            &json!({"path": "a/b/demo.js", "old_string": "\"100\"", "new_string": "\"$$100 $& $1 $'\""}),
            &tmp,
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
    let work = std::env::temp_dir().join(format!("agentcli-rs-sb-work-{}", create_session_id()));
    let outside = std::env::temp_dir().join(format!("agentcli-rs-sb-out-{}", create_session_id()));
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

    // 2. Process-group timeout kills sleep quickly
    let t0 = Instant::now();
    let timed = shell.exec_direct("sleep 30", &work, 300, 64 * 1024, None).await;
    assert!(timed.contains("timed out"));
    assert!(t0.elapsed() < Duration::from_secs(3));

    // 3. Sandbox blocks writing outside cwd (on macOS Seatbelt / Linux bwrap) and strips secrets
    std::env::set_var("OPENAI_API_KEY", "sk-should-not-leak");
    let inside_file = work.join("ok.txt");
    let r_in = shell
        .exec_sandboxed(
            &format!("echo ok > \"{}\" && echo KEY=$OPENAI_API_KEY", inside_file.display()),
            &work,
            5_000,
            64 * 1024,
            None,
        )
        .await;
    assert_eq!(fs::read_to_string(&inside_file).unwrap().trim(), "ok");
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

    let _ = fs::remove_dir_all(&work);
    let _ = fs::remove_dir_all(&outside);
}

// ── In-memory Dependency Inversion test untuk AgentSession + run_turn + slash_commands ──

struct StubLlm(Mutex<String>);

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

struct MemSessions(Mutex<HashMap<String, agentcli::domain::conversation::session::SessionRecord>>);
impl SessionRepoPort for MemSessions {
    fn save(&self, r: &agentcli::domain::conversation::session::SessionRecord) -> Result<String> {
        self.0.lock().unwrap().insert(r.id.clone(), r.clone());
        Ok(r.id.clone())
    }
    fn list(&self, _cwd: Option<&str>, _limit: usize) -> Vec<agentcli::domain::conversation::session::SessionSummary> {
        vec![]
    }
    fn load(&self, reference: &str) -> Option<agentcli::domain::conversation::session::SessionRecord> {
        self.0.lock().unwrap().get(reference).cloned()
    }
}

struct StubSkills;
impl SkillRepoPort for StubSkills {
    fn discover(&self, _cwd: &Path) -> Vec<agentcli::domain::skill::SkillInfo> { vec![] }
    fn load(&self, _cwd: &Path, _name: &str) -> Option<String> { None }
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
    async fn write_file(&self, _: &Value, _: &Path, _: agentcli::domain::ports::ConfirmFn<'_>, _: Option<agentcli::domain::ports::BeforeWriteFn<'_>>) -> Result<String> { Ok("ok".into()) }
    async fn edit_file(&self, _: &Value, _: &Path, _: agentcli::domain::ports::ConfirmFn<'_>, _: Option<agentcli::domain::ports::BeforeWriteFn<'_>>) -> Result<String> { Ok("ok".into()) }
    fn list_dir(&self, _: &Value, _: &Path) -> Result<String> { Ok("ok".into()) }
    fn glob(&self, _: &Value, _: &Path) -> Result<String> { Ok("ok".into()) }
    fn grep(&self, _: &Value, _: &Path) -> Result<String> { Ok("ok".into()) }
}
struct StubShell;
#[async_trait]
impl ShellRunnerPort for StubShell {
    async fn exec_direct(&self, _: &str, _: &Path, _: u64, _: usize, _: Option<agentcli::domain::ports::OutputFn<'_>>) -> String { "ok".into() }
    async fn exec_sandboxed(&self, _: &str, _: &Path, _: u64, _: usize, _: Option<agentcli::domain::ports::OutputFn<'_>>) -> String { "ok".into() }
    fn format_sandbox_status(&self, enabled: bool) -> String { format!("sb={enabled}") }
}
struct StubWeb;
#[async_trait]
impl WebClientPort for StubWeb {
    async fn fetch(&self, _: &str, _: usize, _: bool) -> String { "ok".into() }
    async fn search(&self, _: &str, _: usize, _: bool) -> String { "ok".into() }
}

#[tokio::test]
async fn application_in_memory_di_turn_and_slash_commands() {
    let sessions = Arc::new(MemSessions(Mutex::new(HashMap::new())));
    let mut session = AgentSession::new(
        Arc::new(StubLlm(Mutex::new("openai/gpt-4o-mini".into()))),
        "/virtual".into(),
        false,
        SessionPorts {
            sessions: sessions.clone(),
            skills: Arc::new(StubSkills),
            project_context: Arc::new(StubCtx),
            fs_tools: Arc::new(StubFs),
            shell: Arc::new(StubShell),
            web: Arc::new(StubWeb),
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
    use agentcli::application::slash_commands::{filter_slash_commands, SLASH_COMMANDS};
    assert_eq!(filter_slash_commands("/").len(), SLASH_COMMANDS.len());
    assert!(filter_slash_commands("hello").is_empty());
    assert!(filter_slash_commands("/model flash").is_empty());
    let mo = filter_slash_commands("/mo");
    assert_eq!(mo[0].name, "/model");
    let ch = filter_slash_commands("/ch");
    assert_eq!(ch[0].name, "/checkpoints");
}
