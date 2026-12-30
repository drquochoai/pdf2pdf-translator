//! The local AI CLIs as plain translation pipes: one turn, no tools, no
//! project settings, no session kept, JSON out. Claude Code, Codex and Gemini
//! CLI are supported; each uses the user's own login (API key variables are
//! removed from the child unless asked, so a subscription is not silently
//! replaced by paid API calls).

use anyhow::{anyhow, Context, Result};
use serde_json::Value;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// Which CLI does the translating.
#[derive(Clone, Copy, PartialEq, Eq, Debug, clap::ValueEnum)]
pub enum Ai {
    Claude,
    Codex,
    Gemini,
    /// An OpenAI-compatible HTTP API (through curl; config file only).
    #[value(skip)]
    Api,
    /// Any program: request on stdin, answer on stdout (config file only).
    #[value(skip)]
    Lenh,
}

impl Ai {
    pub fn name(self) -> &'static str {
        match self {
            Ai::Claude => "claude",
            Ai::Codex => "codex",
            Ai::Gemini => "gemini",
            Ai::Api => "api",
            Ai::Lenh => "lenh",
        }
    }
    pub fn from_name(s: &str) -> Option<Ai> {
        Some(match s {
            "claude" => Ai::Claude,
            "codex" => Ai::Codex,
            "gemini" => Ai::Gemini,
            "api" => Ai::Api,
            "lenh" => Ai::Lenh,
            _ => return None,
        })
    }
    /// Model used when none is given ("" = the CLI's own default).
    pub fn default_model(self) -> &'static str {
        match self {
            Ai::Claude => "haiku",
            _ => "",
        }
    }
}

pub struct Agent {
    pub ai: Ai,
    pub exe: PathBuf,
    /// "" = the CLI's default model.
    pub model: String,
    pub timeout: Duration,
    /// Empty directory the CLI runs in (no CLAUDE.md / AGENTS.md / GEMINI.md).
    pub cwd: PathBuf,
    pub keep_api_key: bool,
    /// Let the model think first (more output tokens; off by default).
    pub think: bool,
    /// Ask the CLI for schema-checked JSON (Claude `--json-schema`, Codex
    /// `--output-schema`). Off: plain JSON text parsed leniently here.
    pub schema: bool,
    /// `api`: base URL (before `/chat/completions`).
    pub url: String,
    /// `api`: the key (never printed or logged; goes to curl on stdin).
    pub key: String,
    /// `api`: ask for `response_format: json_object`.
    pub json_mode: bool,
    /// `lenh`: program and arguments with `{he_thong}`, `{model}`, `{anh}`.
    pub cmd: Vec<String>,
    /// Extra environment for the child (e.g. `CLAUDE_CONFIG_DIR` / `CODEX_HOME`
    /// of a second subscription account).
    pub env: Vec<(String, String)>,
    /// Login folder of the CLI (Codex keeps its model list there).
    pub home: Option<PathBuf>,
    lean: std::sync::Mutex<Lean>,
}

impl Agent {
    /// A CLI agent with the usual switches (no API fields).
    pub fn cli(ai: Ai, exe: PathBuf, model: String, timeout: Duration, cwd: PathBuf) -> Self {
        Agent {
            ai,
            exe,
            model,
            timeout,
            cwd,
            keep_api_key: false,
            think: false,
            schema: false,
            url: String::new(),
            key: String::new(),
            json_mode: false,
            cmd: Vec::new(),
            env: Vec::new(),
            home: None,
            lean: Default::default(),
        }
    }
}

/// Codex only: how its own tools and texts are left out of a call. Measured
/// (codex 0.180): without this every call carries ~29k characters of tool
/// definitions, skills, sub-agent rules… and the model can run scripts in a
/// loop (one call = up to 13 round trips, each reading everything again).
#[derive(Default)]
struct Lean {
    /// Settings this Codex version does not know (left out from then on).
    unknown: Vec<String>,
    /// A call with the lean settings came back / they do not work here.
    proven: bool,
    off: bool,
    /// The model list without tools: made once (`None` inside = not possible).
    catalog: Option<Option<PathBuf>>,
}

/// Codex settings that switch off what a translation never needs.
const CODEX_LEAN: [&str; 22] = [
    "features.apps=false",
    "features.plugins=false",
    "features.remote_plugin=false",
    "features.multi_agent=false",
    "features.multi_agent_v2=false",
    "features.code_mode=false",
    "features.code_mode_host=false",
    "features.image_generation=false",
    "features.view_image=false",
    "features.goals=false",
    "features.sleep_tool=false",
    "features.browser_use=false",
    "features.computer_use=false",
    "features.hooks=false",
    "features.tool_suggest=false",
    "features.memories=false",
    "features.workspace_dependencies=false",
    "features.skill_mcp_dependency_install=false",
    "include_permissions_instructions=false",
    "include_environment_context=false",
    "skills.include_instructions=false",
    "project_doc_max_bytes=0",
];

/// The setting a Codex error says it does not know ("unknown configuration
/// field `features.x` …").
fn unknown_setting(msg: &str) -> Option<String> {
    let rest = &msg[msg.find("unknown configuration field")?..];
    rest.split('`').nth(1).map(str::to_string)
}

/// Codex's own model list with every tool taken out of each model.
fn bare_models(list: &Value) -> Option<Value> {
    let mut models = list["models"].as_array()?.clone();
    for m in &mut models {
        let m = m.as_object_mut()?;
        m.insert("tool_mode".into(), "direct".into());
        m.insert("shell_type".into(), "disabled".into());
        m.insert("experimental_supported_tools".into(), serde_json::json!([]));
        m.insert("apply_patch_tool_type".into(), Value::Null);
        m.insert("supports_search_tool".into(), false.into());
        m.shift_remove("multi_agent_version");
    }
    Some(serde_json::json!({ "models": models }))
}

/// What one call cost and returned.
pub struct Reply {
    pub map: serde_json::Map<String, Value>,
    pub input_tokens: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output_tokens: u64,
    pub thinking_tokens: u64,
    pub turns: u64,
    pub cost_usd: f64,
    pub ms: u128,
}

#[derive(Debug)]
pub enum CallError {
    /// Plan limit reached or not logged in: stop, keep what is done.
    Limit(String),
    /// Rate limited / overloaded for now: rest a little, then go on.
    Busy(String),
    /// Anything else (bad JSON, crash, timeout): retry.
    Other(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Limit(m) => write!(f, "hết hạn mức: {m}"),
            CallError::Busy(m) => write!(f, "quá tải / gọi nhanh quá: {m}"),
            CallError::Other(m) => write!(f, "{m}"),
        }
    }
}

/// The CLI's executable. On Windows npm installs `.cmd` wrappers; Claude's
/// real `claude.exe` is used directly (a multi-line system prompt breaks in
/// cmd.exe). Codex and Gemini get only short arguments, so their wrappers do.
pub fn find_exe(ai: Ai, given: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = given {
        return Ok(p.to_path_buf());
    }
    let var = format!("ODT_{}", ai.name().to_uppercase());
    if let Ok(p) = std::env::var(&var) {
        return Ok(PathBuf::from(p));
    }
    let name = match ai {
        Ai::Api => "curl",
        Ai::Lenh => return Err(anyhow!("loại lenh: chương trình lấy từ `lenh`")),
        _ => ai.name(),
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        // Claude's own installer (claude.ai/install.ps1).
        dirs.push(PathBuf::from(home).join(".local/bin"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        // The Codex desktop installer puts the CLI here without touching PATH.
        dirs.push(PathBuf::from(local).join("Programs/OpenAI/Codex/bin"));
    }
    for dir in dirs {
        let exe = dir.join(if cfg!(windows) { format!("{name}.exe") } else { name.to_string() });
        if exe.is_file() {
            return Ok(exe);
        }
        if cfg!(windows) && dir.join(format!("{name}.cmd")).is_file() {
            if ai == Ai::Claude {
                let inner = dir.join("node_modules/@anthropic-ai/claude-code/bin/claude.exe");
                if inner.is_file() {
                    return Ok(inner);
                }
            } else {
                return Ok(dir.join(format!("{name}.cmd")));
            }
        }
    }
    Err(anyhow!(match ai {
        Ai::Claude => "không tìm thấy Claude Code (claude). Cài: npm i -g @anthropic-ai/claude-code, rồi chạy `claude` một lần để đăng nhập; hoặc chỉ đường dẫn bằng --chuong-trinh",
        Ai::Codex => "không tìm thấy Codex CLI (codex). Cài: npm i -g @openai/codex, rồi chạy `codex login`; hoặc chỉ đường dẫn bằng --chuong-trinh / biến ODT_CODEX",
        Ai::Gemini => "không tìm thấy Gemini CLI (gemini). Cài: npm i -g @google/gemini-cli, rồi chạy `gemini` một lần để đăng nhập; hoặc chỉ đường dẫn bằng --chuong-trinh / biến ODT_GEMINI",
        Ai::Api => "không tìm thấy curl (Windows 10/11 có sẵn trong C:\\Windows\\System32); chỉ đường dẫn bằng chuong_trinh",
        Ai::Lenh => "",
    }))
}

impl Agent {
    /// Label stored with each translation and in the log.
    pub fn label(&self) -> String {
        if self.model.is_empty() {
            format!("{}-mac-dinh", self.ai.name())
        } else if matches!(self.ai, Ai::Claude | Ai::Api | Ai::Lenh) {
            self.model.clone()
        } else {
            format!("{}:{}", self.ai.name(), self.model)
        }
    }

    /// `schema` = null: the answer is plain `[n] text` lines (no JSON asked for).
    pub fn translate(&self, system: &str, user: &str, schema: &Value) -> Result<Reply, CallError> {
        self.ask(system, user, schema, &[])
    }

    /// One request; `images` (PNG files) go with it for the vision pass on
    /// scanned pages.
    pub fn ask(&self, system: &str, user: &str, schema: &Value, images: &[PathBuf]) -> Result<Reply, CallError> {
        let mut r = self.ask_raw(system, user, schema, images)?;
        r.map = clean_keys(std::mem::take(&mut r.map));
        Ok(r)
    }

    fn ask_raw(&self, system: &str, user: &str, schema: &Value, images: &[PathBuf]) -> Result<Reply, CallError> {
        match self.ai {
            Ai::Claude => self.ask_claude(system, user, schema, images),
            Ai::Codex => self.ask_codex(system, user, schema, images),
            Ai::Gemini => self.ask_gemini(system, user, images),
            Ai::Api => self.ask_api(system, user, !schema.is_null(), images),
            Ai::Lenh => self.ask_lenh(system, user, images),
        }
    }

    fn ask_claude(&self, system: &str, user: &str, schema: &Value, images: &[PathBuf]) -> Result<Reply, CallError> {
        let t0 = Instant::now();
        let mut cmd = Command::new(&self.exe);
        cmd.args(["-p", "--model", &self.model])
            .args(["--tools", "", "--setting-sources", ""])
            .args(["--strict-mcp-config", "--disable-slash-commands", "--no-session-persistence"])
            .arg("--system-prompt")
            .arg(system);
        // Pictures only go in through the stream-json input (base64 blocks).
        let input = if images.is_empty() {
            cmd.args(["--output-format", "json"]);
            user.to_string()
        } else {
            cmd.args(["--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
            let mut content = Vec::new();
            for p in images {
                let data = std::fs::read(p).map_err(|e| CallError::Other(format!("đọc {}: {e}", p.display())))?;
                content.push(serde_json::json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": b64(&data)}}));
            }
            content.push(serde_json::json!({"type": "text", "text": user}));
            serde_json::json!({"type": "user", "message": {"role": "user", "content": content}}).to_string() + "\n"
        };
        if self.schema && !schema.is_null() {
            cmd.arg("--json-schema").arg(schema.to_string());
        }
        if !self.think {
            // Translation needs no hidden reasoning: ~60% fewer output tokens.
            cmd.env("MAX_THINKING_TOKENS", "0")
                .env("CLAUDE_CODE_DISABLE_THINKING", "1")
                .env("CLAUDE_CODE_DISABLE_ADAPTIVE_THINKING", "1")
                .args(["--effort", "low", "--settings", r#"{"alwaysThinkingEnabled":false}"#]);
        }
        // Nothing but the translation request in the prompt (and no date that
        // changes daily and would break the prompt cache).
        for v in [
            "CLAUDE_CODE_DISABLE_CLAUDE_MDS",
            "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
            "CLAUDE_CODE_DISABLE_ENVIRONMENT_INFO",
            "CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS",
            "CLAUDE_CODE_DISABLE_CURRENT_DATE",
            "DISABLE_AUTOUPDATER",
            "DISABLE_ERROR_REPORTING",
        ] {
            cmd.env(v, "1");
        }
        if !self.keep_api_key {
            cmd.env_remove("ANTHROPIC_API_KEY");
        }
        let (status, stdout, stderr) = self.run(cmd, &input, t0)?;
        // json: one object; stream-json: one event per line, the last is "result".
        let v: Value = stdout
            .lines()
            .rev()
            .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
            .find(|v| v["type"] == "result")
            .or_else(|| serde_json::from_str(stdout.trim()).ok())
            .ok_or_else(|| classify(&format!("{} {}", stdout.trim(), stderr.trim()), status.code()))?;
        if v["is_error"].as_bool().unwrap_or(false) || v["subtype"] != "success" {
            let msg = v["result"].as_str().unwrap_or(&stdout).to_string();
            return Err(classify(&msg, status.code()));
        }
        let map = match &v["structured_output"] {
            Value::Object(m) => m.clone(),
            _ => as_map(v["result"].as_str().unwrap_or(""))?,
        };
        let u = &v["usage"];
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        Ok(Reply {
            map,
            input_tokens: n("input_tokens"),
            cache_read: n("cache_read_input_tokens"),
            cache_write: n("cache_creation_input_tokens"),
            output_tokens: n("output_tokens"),
            thinking_tokens: u["output_tokens_details"]["thinking_tokens"].as_u64().unwrap_or(0),
            turns: v["num_turns"].as_u64().unwrap_or(0),
            cost_usd: v["total_cost_usd"].as_f64().unwrap_or(0.0),
            ms: t0.elapsed().as_millis(),
        })
    }

    /// The settings of `Lean` for the next call; empty = not used here.
    fn codex_lean(&self) -> Vec<String> {
        let mut l = self.lean.lock().unwrap_or_else(|e| e.into_inner());
        if l.off {
            return Vec::new();
        }
        if l.catalog.is_none() {
            let made = self.home.as_ref().and_then(|h| {
                let list: Value = serde_json::from_slice(&std::fs::read(h.join("models_cache.json")).ok()?).ok()?;
                let bare = bare_models(&list)?;
                // A model Codex has not listed yet must keep Codex's own data.
                let known = self.model.is_empty() || bare["models"].as_array()?.iter().any(|m| m["slug"] == self.model.as_str());
                known.then(|| write_if_changed(&self.cwd.join("models.json"), &bare.to_string()).ok())?
            });
            l.catalog = Some(made);
        }
        let mut v: Vec<String> = CODEX_LEAN.iter().map(|s| s.to_string()).collect();
        if let Some(Some(p)) = &l.catalog {
            v.push(format!("model_catalog_json={}", toml_str(p)));
        }
        v.retain(|s| !l.unknown.iter().any(|u| s.split('=').next() == Some(u.as_str())));
        v
    }

    /// One Codex call with the lean settings. Another Codex version may not
    /// know some of them (left out one by one) or refuse them altogether
    /// (a call without them works: not used any more).
    fn ask_codex(&self, system: &str, user: &str, schema: &Value, images: &[PathBuf]) -> Result<Reply, CallError> {
        loop {
            let lean = self.codex_lean();
            let e = match self.codex_once(system, user, schema, images, &lean) {
                Err(CallError::Other(e)) if !lean.is_empty() => e,
                r => return r,
            };
            let mut l = self.lean.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(u) = unknown_setting(&e).filter(|u| lean.iter().any(|s| s.split('=').next() == Some(u.as_str()))) {
                if !l.unknown.contains(&u) {
                    l.unknown.push(u);
                }
                continue;
            }
            // Timed out: slow or offline, nothing to do with the settings.
            if l.proven || e.starts_with("quá ") {
                return Err(CallError::Other(e));
            }
            drop(l);
            let r = self.codex_once(system, user, schema, images, &[]);
            if r.is_ok() {
                self.lean.lock().unwrap_or_else(|e| e.into_inner()).off = true;
                crate::say!("[codex] bản Codex này không nhận chế độ gọn — chạy kiểu cũ (tốn thêm token mỗi lượt).");
            }
            return r;
        }
    }

    /// `codex exec`: the system prompt replaces Codex's own instructions
    /// (`model_instructions_file`, ~5k tokens less per call), shell tools are
    /// off, the sandbox is read-only and nothing is asked or kept.
    fn codex_once(&self, system: &str, user: &str, schema: &Value, images: &[PathBuf], lean: &[String]) -> Result<Reply, CallError> {
        let t0 = Instant::now();
        let sys = system_file(&self.cwd, system)?;
        let mut cmd = Command::new(&self.exe);
        cmd.args(["exec", "--json", "--ephemeral", "--skip-git-repo-check", "--ignore-user-config", "--ignore-rules"])
            .args(["-s", "read-only", "-C"])
            .arg(&self.cwd)
            .args(["-c", "approval_policy=never", "-c", "web_search=disabled"])
            .args(["-c", "features.shell_tool=false", "-c", "features.unified_exec=false"])
            .arg("-c")
            .arg(format!("model_instructions_file={}", toml_str(&sys)))
            .arg("-c")
            .arg(format!("model_reasoning_effort={}", if self.think { "medium" } else { "low" }));
        for s in lean {
            cmd.arg("-c").arg(s);
        }
        if !self.model.is_empty() {
            cmd.args(["-m", &self.model]);
        }
        if self.schema && !schema.is_null() {
            let f = write_if_changed(&self.cwd.join("schema.json"), &schema.to_string())?;
            cmd.arg("--output-schema").arg(f);
        }
        // The child runs in its own empty folder: paths must be absolute.
        for p in images {
            cmd.arg(format!("--image={}", abs(p).display()));
        }
        cmd.arg("-");
        if !self.keep_api_key {
            cmd.env_remove("OPENAI_API_KEY").env_remove("CODEX_API_KEY");
        }
        let (status, stdout, stderr) = self.run(cmd, user, t0)?;
        let mut text = None;
        let mut usage = Value::Null;
        let mut error = None;
        for v in stdout.lines().filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok()) {
            match v["type"].as_str().unwrap_or("") {
                "item.completed" if v["item"]["type"] == "agent_message" => {
                    text = v["item"]["text"].as_str().map(str::to_string);
                }
                "turn.completed" => usage = v["usage"].clone(),
                "error" => error = v["message"].as_str().map(str::to_string),
                "turn.failed" => error = v["error"]["message"].as_str().map(str::to_string).or(error),
                _ => {}
            }
        }
        let Some(text) = text else {
            let msg = error.unwrap_or_else(|| format!("{} {}", stdout.trim(), stderr.trim()));
            return Err(classify(&msg, status.code()));
        };
        if !lean.is_empty() {
            self.lean.lock().unwrap_or_else(|e| e.into_inner()).proven = true;
        }
        let n = |k: &str| usage[k].as_u64().unwrap_or(0);
        let cached = n("cached_input_tokens");
        Ok(Reply {
            map: as_map(&text)?,
            input_tokens: n("input_tokens").saturating_sub(cached),
            cache_read: cached,
            cache_write: n("cache_write_input_tokens"),
            output_tokens: n("output_tokens"),
            thinking_tokens: n("reasoning_output_tokens"),
            turns: 1,
            cost_usd: 0.0,
            ms: t0.elapsed().as_millis(),
        })
    }

    /// Gemini CLI headless: `GEMINI_SYSTEM_MD` replaces its system prompt,
    /// the request comes on stdin, pictures as `@file` in the prompt.
    fn ask_gemini(&self, system: &str, user: &str, images: &[PathBuf]) -> Result<Reply, CallError> {
        let t0 = Instant::now();
        let sys = system_file(&self.cwd, system)?;
        let mut cmd = Command::new(&self.exe);
        let mut prompt = String::from("Làm theo yêu cầu ở trên. Chỉ trả JSON.");
        for p in images {
            prompt.push_str(&format!(" @{}", abs(p).display().to_string().replace('\\', "/")));
        }
        cmd.args(["--output-format", "json", "-p"]).arg(&prompt).env("GEMINI_SYSTEM_MD", &sys);
        if !self.model.is_empty() {
            cmd.args(["-m", &self.model]);
        }
        if !self.keep_api_key {
            cmd.env_remove("GEMINI_API_KEY").env_remove("GOOGLE_API_KEY");
        }
        let (status, stdout, stderr) = self.run(cmd, user, t0)?;
        let start = stdout.find('{').unwrap_or(0);
        let v: Value = serde_json::from_str(stdout[start..].trim())
            .map_err(|_| classify(&format!("{} {}", stdout.trim(), stderr.trim()), status.code()))?;
        if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
            return Err(classify(&e.to_string(), status.code()));
        }
        let mut r = Reply {
            map: as_map(v["response"].as_str().unwrap_or(""))?,
            input_tokens: 0,
            cache_read: 0,
            cache_write: 0,
            output_tokens: 0,
            thinking_tokens: 0,
            turns: 1,
            cost_usd: 0.0,
            ms: t0.elapsed().as_millis(),
        };
        if let Some(models) = v["stats"]["models"].as_object() {
            for m in models.values() {
                let t = &m["tokens"];
                let n = |k: &str| t[k].as_u64().unwrap_or(0);
                r.cache_read += n("cached");
                r.input_tokens += n("prompt").saturating_sub(n("cached"));
                r.output_tokens += n("candidates");
                r.thinking_tokens += n("thoughts");
            }
        }
        Ok(r)
    }

    /// OpenAI-compatible `POST {url}/chat/completions` through curl. The key
    /// goes in curl's config on stdin (never on the command line, never in a
    /// file); the body is a file in the empty folder, removed afterwards.
    fn ask_api(&self, system: &str, user: &str, json: bool, images: &[PathBuf]) -> Result<Reply, CallError> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let t0 = Instant::now();
        let content = if images.is_empty() {
            Value::String(user.to_string())
        } else {
            let mut parts = Vec::new();
            for p in images {
                let data = std::fs::read(p).map_err(|e| CallError::Other(format!("đọc {}: {e}", p.display())))?;
                parts.push(serde_json::json!({"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{}", b64(&data))}}));
            }
            parts.push(serde_json::json!({"type": "text", "text": user}));
            Value::Array(parts)
        };
        let mut body = serde_json::json!({
            "model": self.model,
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": content}],
            "temperature": 0.2,
            "stream": false,
        });
        if self.json_mode && json {
            body["response_format"] = serde_json::json!({"type": "json_object"});
        }
        let file = self.cwd.join(format!("yeu-cau-{}-{}.json", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::write(&file, body.to_string()).map_err(|e| CallError::Other(format!("ghi {}: {e}", file.display())))?;
        let mut conf = format!(
            "url = {}\nrequest = \"POST\"\nheader = \"Content-Type: application/json\"\ndata-binary = {}\nwrite-out = \"\\n%{{http_code}}\"\nmax-time = {}\nsilent\nshow-error\n",
            curl_q(&format!("{}/chat/completions", self.url.trim_end_matches('/'))),
            curl_q(&format!("@{}", abs(&file).display())),
            self.timeout.as_secs()
        );
        if !self.key.is_empty() {
            conf.push_str(&format!("header = {}\n", curl_q(&format!("Authorization: Bearer {}", self.key))));
        }
        let mut cmd = Command::new(&self.exe);
        cmd.args(["-K", "-"]);
        let res = self.run(cmd, &conf, t0);
        let _ = std::fs::remove_file(&file);
        let (status, stdout, stderr) = res?;
        let hide = |m: &str| if self.key.is_empty() { m.to_string() } else { m.replace(&self.key, "***") };
        let (text, code) = stdout.trim_end().rsplit_once('\n').unwrap_or(("", stdout.trim()));
        let code: u16 = code.trim().parse().unwrap_or(0);
        if code != 200 {
            let msg = hide(&format!("HTTP {code}: {} {}", text.trim(), stderr.trim()));
            return Err(match code {
                401 | 403 => CallError::Limit(msg.chars().take(400).collect()),
                429 | 502 | 503 | 504 | 529 if is_rate(&msg) || !is_quota(&msg) => CallError::Busy(msg.chars().take(400).collect()),
                _ => classify(&msg, status.code()),
            });
        }
        let v: Value = serde_json::from_str(text.trim()).map_err(|_| CallError::Other(hide(&format!("API trả về không phải JSON: {}", text.chars().take(300).collect::<String>()))))?;
        let answer = v["choices"][0]["message"]["content"].as_str().unwrap_or("");
        let u = &v["usage"];
        let cached = u["prompt_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0);
        Ok(Reply {
            map: as_map(answer)?,
            input_tokens: u["prompt_tokens"].as_u64().unwrap_or(0).saturating_sub(cached),
            cache_read: cached,
            cache_write: 0,
            output_tokens: u["completion_tokens"].as_u64().unwrap_or(0),
            thinking_tokens: u["completion_tokens_details"]["reasoning_tokens"].as_u64().unwrap_or(0),
            turns: 1,
            cost_usd: 0.0,
            ms: t0.elapsed().as_millis(),
        })
    }

    /// Any program: `{he_thong}` = system prompt file (else the system prompt
    /// goes first on stdin), `{model}`, `{anh}` = picture paths. Its stdout
    /// must hold the JSON answer.
    fn ask_lenh(&self, system: &str, user: &str, images: &[PathBuf]) -> Result<Reply, CallError> {
        let t0 = Instant::now();
        let sys = system_file(&self.cwd, system)?;
        let sys_s = abs(&sys).display().to_string();
        let pics: Vec<String> = images.iter().map(|p| abs(p).display().to_string()).collect();
        let mut args = Vec::new();
        let mut sys_used = false;
        for a in self.cmd.iter().skip(1) {
            if a == "{anh}" {
                args.extend(pics.iter().cloned());
                continue;
            }
            sys_used |= a.contains("{he_thong}");
            args.push(a.replace("{he_thong}", &sys_s).replace("{model}", &self.model).replace("{anh}", &pics.join(" ")));
        }
        let mut cmd = Command::new(&self.exe);
        cmd.args(&args);
        let input = if sys_used { user.to_string() } else { format!("{system}\n\n{user}") };
        let (status, stdout, stderr) = self.run(cmd, &input, t0)?;
        if !status.success() {
            return Err(classify(&format!("{} {}", stdout.trim(), stderr.trim()), status.code()));
        }
        Ok(Reply {
            map: as_map(&stdout)?,
            input_tokens: 0,
            cache_read: 0,
            cache_write: 0,
            output_tokens: 0,
            thinking_tokens: 0,
            turns: 1,
            cost_usd: 0.0,
            ms: t0.elapsed().as_millis(),
        })
    }

    /// Start the child, feed stdin, read both pipes on threads (a full pipe
    /// never blocks it), stop it after the time limit.
    fn run(&self, mut cmd: Command, input: &str, t0: Instant) -> Result<(ExitStatus, String, String), CallError> {
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        cmd.current_dir(&self.cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| CallError::Other(format!("không chạy được {}: {e}", self.exe.display())))?;
        {
            let mut stdin = child.stdin.take().unwrap();
            stdin
                .write_all(input.as_bytes())
                .map_err(|e| CallError::Other(format!("ghi stdin: {e}")))?;
        }
        let mut so = child.stdout.take().unwrap();
        let mut se = child.stderr.take().unwrap();
        let out_t = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = so.read_to_string(&mut s);
            s
        });
        let err_t = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = se.read_to_string(&mut s);
            s
        });
        // A 200 ms nap that took far longer means the PC slept: that time
        // does not count toward the timeout (else every running call "times
        // out" at once on wake-up).
        let mut slept = Duration::ZERO;
        let mut last = Instant::now();
        let status = loop {
            let gap = last.elapsed();
            if gap > Duration::from_secs(20) {
                slept += gap;
            }
            last = Instant::now();
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if t0.elapsed().saturating_sub(slept) > self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(CallError::Other(format!("quá {} giây", self.timeout.as_secs())));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(200)),
                Err(e) => return Err(CallError::Other(e.to_string())),
            }
        };
        Ok((status, out_t.join().unwrap_or_default(), err_t.join().unwrap_or_default()))
    }
}

fn abs(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Models often copy the label of a passage into its key: "391.4|h|22",
/// "391.3+", "[391.5|164]" instead of "391.5". Those answers were dropped as
/// missing (a quarter of a batch at times) and the passages printed in English.
/// A key that starts with a passage id ("<page>.<id>", "<page>.s<n>") is cut
/// back to that id; an exact key wins over a cleaned one. Other keys stay.
pub fn clean_keys(map: serde_json::Map<String, Value>) -> serde_json::Map<String, Value> {
    fn id_of(k: &str) -> Option<&str> {
        let k = k.trim().trim_start_matches('[');
        let b = k.as_bytes();
        let mut i = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == 0 || b.get(i) != Some(&b'.') {
            return None;
        }
        let mut j = i + 1;
        if b.get(j) == Some(&b's') {
            j += 1;
        }
        let d0 = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        // The id must end there: "12.3" in "12.34" is not "12.3".
        if j == d0 || b.get(j).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'.') {
            return None;
        }
        Some(&k[..j])
    }
    let mut out = serde_json::Map::with_capacity(map.len());
    let mut moved = Vec::new();
    for (k, v) in map {
        match id_of(&k) {
            Some(id) if id != k => moved.push((id.to_string(), v)),
            _ => {
                out.insert(k, v);
            }
        }
    }
    for (id, v) in moved {
        out.entry(id).or_insert(v);
    }
    out
}

/// `[12] text` → (12, text).
fn numbered(line: &str) -> Option<(&str, &str)> {
    let (n, t) = line.trim_start().strip_prefix('[')?.split_once(']')?;
    (!n.is_empty() && n.len() < 6 && n.bytes().all(|c| c.is_ascii_digit()) && !t.starts_with([',', '('])).then(|| (n, t.trim()))
}

/// An answer of `[n] text` lines (small files). A wrapped line belongs to the
/// passage above; after an empty line it is a remark of the AI and is dropped.
fn as_lines(text: &str) -> Option<serde_json::Map<String, Value>> {
    let mut out = serde_json::Map::new();
    let mut last: Option<String> = None;
    for l in text.lines() {
        if let Some((n, t)) = numbered(l) {
            out.insert(n.to_string(), Value::String(t.to_string()));
            last = Some(n.to_string());
        } else if l.trim().is_empty() || l.trim_start().starts_with("```") {
            last = None;
        } else if let Some(Value::String(s)) = last.as_ref().and_then(|k| out.get_mut(k)) {
            s.push(' ');
            s.push_str(l.trim());
        }
    }
    (!out.is_empty()).then_some(out)
}

/// An answer that came through but cannot be used (often a refusal of one
/// passage): the passage's trouble, not the account's (`pool::lane_failed`).
pub const UNREADABLE: &str = "câu trả lời không phải JSON";

fn as_map(text: &str) -> Result<serde_json::Map<String, Value>, CallError> {
    if text.lines().find(|l| !l.trim().is_empty() && !l.starts_with("```")).is_some_and(|l| numbered(l).is_some()) {
        if let Some(m) = as_lines(text) {
            return Ok(m);
        }
    }
    match odt_base::jsonfix::parse_lenient(text) {
        Ok(Value::Object(m)) => Ok(m),
        // The start of the answer goes into the log: a refusal shows as such.
        _ => Err(CallError::Other(format!(
            "{UNREADABLE}: {}",
            text.trim().chars().take(200).collect::<String>().replace('\n', " ")
        ))),
    }
}

/// Same content = same file untouched (its text is the cached prompt prefix).
fn write_if_changed(path: &Path, text: &str) -> Result<PathBuf, CallError> {
    if std::fs::read_to_string(path).ok().as_deref() != Some(text) {
        std::fs::write(path, text).map_err(|e| CallError::Other(format!("ghi {}: {e}", path.display())))?;
    }
    Ok(path.to_path_buf())
}

/// The system prompt in a file named by its hash: two prompts (text pages,
/// scans) never overwrite each other between parallel calls, and the same
/// prompt is the same file (the cached prefix).
fn system_file(dir: &Path, text: &str) -> Result<PathBuf, CallError> {
    let h = blake3::hash(text.as_bytes()).to_hex();
    write_if_changed(&dir.join(format!("system-{}.md", &h[..10])), text)
}

/// A value for curl's config file: double quotes, backslash escapes.
fn curl_q(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A path as a TOML string for `codex -c key=value`.
fn toml_str(p: &Path) -> String {
    let s = p.display().to_string().replace('\\', "/");
    format!("\"{}\"", s.replace('"', "\\\""))
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                out.push(T[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Words of a plan / daily quota or a login problem (long wait).
fn is_quota(m: &str) -> bool {
    let m = m.to_lowercase();
    [
        "usage limit",
        "usage_limit",
        "limit reached",
        "resets",
        "quota",
        "per day",
        "daily",
        "resource_exhausted",
        "not logged in",
        "please run /login",
        "codex login",
        "invalid api key",
        "unauthorized",
        "authentication",
    ]
    .iter()
    .any(|k| m.contains(k))
}

/// Not logged in / bad key: waiting for a reset does not help.
pub fn is_login_problem(m: &str) -> bool {
    let m = m.to_lowercase();
    ["not logged in", "please run /login", "codex login", "invalid api key", "unauthorized", "authentication"].iter().any(|k| m.contains(k))
}

/// A per-minute rate limit / overload (short wait), not a plan quota.
fn is_rate(m: &str) -> bool {
    let m = m.to_lowercase();
    let quota = ["quota", "per day", "daily", "usage limit", "usage_limit"].iter().any(|k| m.contains(k));
    !quota
        && ["rate limit", "rate_limit", "too many requests", "\"code\":429", "overloaded", "529", "try again later"]
            .iter()
            .any(|k| m.contains(k))
}

fn classify(msg: &str, code: Option<i32>) -> CallError {
    let short: String = msg.chars().take(400).collect();
    if is_rate(msg) {
        CallError::Busy(short)
    } else if is_quota(msg) {
        CallError::Limit(short)
    } else {
        CallError::Other(format!("mã thoát {code:?}: {short}"))
    }
}

/// Used by `--thu`: no AI, the source with a marker, to test the layout free.
pub fn mock(user: &str) -> serde_json::Map<String, Value> {
    let mut m = serde_json::Map::new();
    for line in user.lines() {
        if let Some(rest) = line.strip_prefix('[') {
            if let Some((head, text)) = rest.split_once("] ") {
                let key = head.split('|').next().unwrap_or("").trim_end_matches('+');
                m.insert(key.to_string(), Value::String(fake_vi(text)));
            }
        }
    }
    m
}

/// A stand-in translation for layout tests: Vietnamese-looking letters (so a
/// leftover original line is easy to tell apart) and about 12 % longer, like
/// a real Vietnamese translation. Numbers and markers are kept.
pub fn fake_vi(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let mut n = 0;
    for ch in text.chars() {
        let c = match ch {
            'a' => 'á',
            'e' => 'ề',
            'o' => 'ộ',
            'u' => 'ư',
            'i' => 'í',
            'A' => 'Ă',
            'E' => 'Ê',
            'O' => 'Ơ',
            _ => ch,
        };
        out.push(c);
        if ch.is_alphabetic() {
            n += 1;
            if n % 8 == 0 {
                out.push('n');
            }
        }
    }
    out
}

pub fn ensure_dir(p: &Path) -> Result<()> {
    std::fs::create_dir_all(p).with_context(|| format!("tạo {}", p.display()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn copied_labels_in_keys_are_cut_back_to_the_id() {
        let m: serde_json::Map<String, Value> = serde_json::from_str(
            r#"{"391.3+":"a","391.4|h|22":"b","[391.5|164]":"c","391.6":"exact","391.6|9":"dup","12.s3|1":"d","12.34":"e","styles":"x"}"#,
        )
        .unwrap();
        let m = clean_keys(m);
        assert_eq!(m["391.3"], "a");
        assert_eq!(m["391.4"], "b");
        assert_eq!(m["391.5"], "c");
        assert_eq!(m["391.6"], "exact");
        assert_eq!(m["12.s3"], "d");
        assert_eq!(m["12.34"], "e");
        assert!(m.contains_key("styles") && !m.contains_key("12.3"));
    }

    use super::*;

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(b64(b""), "");
        assert_eq!(b64(b"f"), "Zg==");
        assert_eq!(b64(b"fo"), "Zm8=");
        assert_eq!(b64(b"foo"), "Zm9v");
        assert_eq!(b64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn limits_are_told_apart() {
        assert!(matches!(classify("You've hit your usage limit", Some(1)), CallError::Limit(_)));
        assert!(matches!(classify("RESOURCE_EXHAUSTED", Some(1)), CallError::Limit(_)));
        assert!(matches!(classify("bad json", Some(1)), CallError::Other(_)));
        assert!(matches!(classify("429 Too Many Requests", Some(1)), CallError::Busy(_)));
        assert!(matches!(classify("Overloaded", Some(1)), CallError::Busy(_)));
        assert!(matches!(classify("Rate limit reached, try again in 2s", Some(1)), CallError::Busy(_)));
        assert!(matches!(classify("Claude AI usage limit reached|1735000000", Some(1)), CallError::Limit(_)));
        assert!(matches!(classify("You exceeded your current quota (rate limit)", Some(1)), CallError::Limit(_)));
    }

    #[test]
    fn codex_settings_it_does_not_know_are_found() {
        let e = "Error: unknown configuration field `features.goals` for -c/--config. Use a dedicated flag";
        assert_eq!(unknown_setting(e).as_deref(), Some("features.goals"));
        assert!(unknown_setting("stream error").is_none());
        let a = Agent::cli(Ai::Codex, "codex".into(), "m".into(), Duration::from_secs(1), ".".into());
        let n = a.codex_lean().len();
        assert_eq!(n, CODEX_LEAN.len());
        a.lean.lock().unwrap().unknown.push("features.goals".into());
        assert_eq!(a.codex_lean().len(), n - 1);
    }

    #[test]
    fn the_model_list_loses_its_tools() {
        let v = serde_json::json!({"models": [{"slug": "m", "tool_mode": "code_mode_only", "multi_agent_version": "v2", "context_window": 9}]});
        let b = bare_models(&v).unwrap();
        let m = &b["models"][0];
        assert_eq!((m["tool_mode"].as_str(), m["context_window"].as_u64()), (Some("direct"), Some(9)));
        assert!(m.get("multi_agent_version").is_none());
        assert!(bare_models(&serde_json::json!({})).is_none());
    }

    #[test]
    fn curl_values_are_quoted() {
        assert_eq!(curl_q(r#"C:\a "b""#), r#""C:\\a \"b\"""#);
    }

    #[test]
    fn numbered_lines_are_read() {
        let m = as_map("```\n[1] Một | hai\n[2] [cười]\n[3] dài\nnối tiếp {x}\n```\n\nGhi chú của AI").unwrap();
        assert_eq!(m["1"], "Một | hai");
        assert_eq!(m["2"], "[cười]");
        assert_eq!(m["3"], "dài nối tiếp {x}");
        assert_eq!(m.len(), 3);
        // JSON answers are read as before; a refusal is still an error.
        assert_eq!(as_map("{\"1.1\": \"[1] a\"}").unwrap()["1.1"], "[1] a");
        assert!(as_map("I cannot help with that.").is_err());
    }
}
