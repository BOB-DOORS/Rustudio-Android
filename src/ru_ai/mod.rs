//! **RuAI** — Autonomous AI Agent for Rustudio (placed beside `MCP` in the top bar).
//!
//! Features:
//! - Connect to **any AI model / provider in the world**: OpenAI, Anthropic,
//!   Google Gemini, OpenRouter, Groq, DeepSeek, Mistral, xAI Grok, Ollama/Local,
//!   Custom OpenAI-compatible Base URL, OR **OpenCode** (local server
//!   `http://127.0.0.1:4096` / OpenCode auth token import).
//! - Persistent `0o600` credential storage in `rustudio_core::paths::config()/rustudio/ruai.json`
//!   (Android app-private storage + Desktop config dir; keys are NEVER logged).
//! - **500+ Studio Tools** across 16 domains (including **RuANIMATOR** & **Smart Bones**)
//!   with a strict compile-time + runtime firewall blocking Studio Settings / Renderer / Graphics.

pub mod exec;
pub mod policy;
pub mod tools;

use crate::app::Editor;
use crate::studio_ui::theme;
use egui::{Color32, CornerRadius, RichText, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiProvider {
    OpenAi,
    Anthropic,
    Gemini,
    OpenRouter,
    Groq,
    DeepSeek,
    Mistral,
    Xai,
    Ollama,
    OpenCode,
    CustomOpenAi,
}

impl Default for AiProvider {
    fn default() -> Self {
        Self::OpenRouter
    }
}

impl AiProvider {
    pub const ALL: [Self; 11] = [
        Self::OpenRouter,
        Self::OpenAi,
        Self::Anthropic,
        Self::Gemini,
        Self::OpenCode,
        Self::Groq,
        Self::DeepSeek,
        Self::Mistral,
        Self::Xai,
        Self::Ollama,
        Self::CustomOpenAi,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic (Claude)",
            Self::Gemini => "Google Gemini",
            Self::OpenRouter => "OpenRouter (Any Model)",
            Self::Groq => "Groq",
            Self::DeepSeek => "DeepSeek",
            Self::Mistral => "Mistral",
            Self::Xai => "xAI (Grok)",
            Self::Ollama => "Ollama (Local)",
            Self::OpenCode => "OpenCode (Local / Login)",
            Self::CustomOpenAi => "Custom OpenAI-Compatible",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::Groq => "https://api.groq.com/openai/v1",
            Self::DeepSeek => "https://api.deepseek.com/v1",
            Self::Mistral => "https://api.mistral.ai/v1",
            Self::Xai => "https://api.x.ai/v1",
            Self::Ollama => "http://127.0.0.1:11434/v1",
            Self::OpenCode => "http://127.0.0.1:4096",
            Self::CustomOpenAi => "https://api.openai.com/v1",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::OpenAi => "gpt-4o",
            Self::Anthropic => "claude-sonnet-4-20250514",
            Self::Gemini => "gemini-2.5-flash",
            Self::OpenRouter => "anthropic/claude-sonnet-4",
            Self::Groq => "llama-3.3-70b-versatile",
            Self::DeepSeek => "deepseek-chat",
            Self::Mistral => "mistral-large-latest",
            Self::Xai => "grok-3-mini",
            Self::Ollama => "qwen2.5-coder:7b",
            Self::OpenCode => "opencode/default",
            Self::CustomOpenAi => "gpt-4o",
        }
    }

    pub fn needs_key(self) -> bool {
        !matches!(self, Self::Ollama | Self::OpenCode)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuAiConfig {
    pub provider: AiProvider,
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub opencode_token: String,
    pub auto_execute_tools: bool,
}

impl Default for RuAiConfig {
    fn default() -> Self {
        let provider = AiProvider::OpenRouter;
        Self {
            provider,
            api_key: String::new(),
            base_url: provider.default_base_url().to_string(),
            model: provider.default_model().to_string(),
            opencode_token: String::new(),
            auto_execute_tools: true,
        }
    }
}

impl RuAiConfig {
    fn path() -> PathBuf {
        rustudio_core::paths::config()
            .join("rustudio")
            .join("ruai.json")
    }

    pub fn load() -> Self {
        let p = Self::path();
        std::fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let p = Self::path();
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
        }
        let tmp = p.with_extension("json.tmp");
        let data = serde_json::to_string_pretty(self).map_err(|e| format!("Serialize error: {e}"))?;
        std::fs::write(&tmp, data).map_err(|e| format!("Write error: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &p).map_err(|e| format!("Rename error: {e}"))?;
        Ok(())
    }

    pub fn is_connected(&self) -> bool {
        match self.provider {
            AiProvider::Ollama => !self.base_url.trim().is_empty(),
            AiProvider::OpenCode => !self.base_url.trim().is_empty() || !self.opencode_token.trim().is_empty(),
            _ => !self.api_key.trim().is_empty(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelTab {
    Chat,
    Login,
    Tools,
}

#[derive(Clone, Debug)]
pub struct ChatMessage {
    pub role: String, // "user" | "assistant" | "tool"
    pub text: String,
}

struct AiReply {
    assistant_text: String,
    tool_calls: Vec<(String, Value)>,
}

pub struct RuAi {
    pub panel_open: bool,
    pub cfg: RuAiConfig,
    tab: PanelTab,
    input: String,
    messages: Vec<ChatMessage>,
    tool_search: String,
    status: Option<String>,
    pending_rx: Option<Receiver<Result<AiReply, String>>>,
    reveal_key: bool,
}

impl Default for RuAi {
    fn default() -> Self {
        let cfg = RuAiConfig::load();
        let tab = if cfg.is_connected() {
            PanelTab::Chat
        } else {
            PanelTab::Login
        };
        Self {
            panel_open: false,
            cfg,
            tab,
            input: String::new(),
            messages: vec![ChatMessage {
                role: "assistant".into(),
                text: format!(
                    "RuAI ready with {} Studio tools (including RuANIMATOR & Smart Bones; Studio Settings / Renderer / Graphics strictly protected). Connect your API key or OpenCode login to begin.",
                    tools::catalog().len()
                ),
            }],
            tool_search: String::new(),
            status: None,
            pending_rx: None,
            reveal_key: false,
        }
    }
}

fn system_prompt() -> String {
    format!(
        "You are RuAI, the autonomous AI agent inside Rustudio (Roblox Studio for Android & Desktop). \
         You have {} Studio tools across Instances, Properties, Geometry, Luau Scripting, Terrain, Lighting, \
         Rigging, Smart Bones, RuANIMATOR, GUI, VFX, Audio, Camera, Playtest, Explorer, and Cloud. \
         You MUST NEVER touch Studio Settings, Renderer, or Graphics settings. \
         To run a tool, include a JSON block on its own line: \
         ```tool\n{{\"tool\": \"<tool_name>\", \"args\": {{...}}}}\n``` \
         You can call `ruai_search_tools` with `{{\"query\": \"...\"}}` to discover exact tool names.",
        tools::catalog().len()
    )
}

fn extract_tool_calls(text: &str) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("```tool") {
        let after = &rest[start + 7..];
        let Some(end) = after.find("```") else { break };
        let body = after[..end].trim();
        if let Ok(v) = serde_json::from_str::<Value>(body) {
            if let Some(name) = v.get("tool").and_then(|x| x.as_str()) {
                let args = v.get("args").cloned().unwrap_or_else(|| json!({}));
                out.push((name.to_string(), args));
            }
        }
        rest = &after[end + 3..];
    }
    out
}

fn call_provider(cfg: &RuAiConfig, history: &[ChatMessage]) -> Result<AiReply, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();

    let base = cfg.base_url.trim().trim_end_matches('/');
    let sys = system_prompt();

    let text = match cfg.provider {
        AiProvider::Anthropic => {
            let msgs: Vec<Value> = history
                .iter()
                .filter(|m| m.role == "user" || m.role == "assistant")
                .map(|m| json!({ "role": m.role, "content": m.text }))
                .collect();
            let payload = json!({
                "model": cfg.model.trim(),
                "max_tokens": 2048,
                "system": sys,
                "messages": msgs,
            });
            let url = format!("{base}/messages");
            let mut resp = agent
                .post(&url)
                .header("x-api-key", cfg.api_key.trim())
                .header("anthropic-version", "2023-06-01")
                .header("content-type", "application/json")
                .send_json(&payload)
                .map_err(|e| format!("Anthropic request failed: {e}"))?;
            let body: Value = resp.body_mut().read_json().map_err(|e| format!("Invalid JSON: {e}"))?;
            body.pointer("/content/0/text")
                .and_then(|v| v.as_str())
                .unwrap_or("(empty response)")
                .to_string()
        }
        AiProvider::Gemini => {
            let contents: Vec<Value> = history
                .iter()
                .filter(|m| m.role == "user" || m.role == "assistant")
                .map(|m| {
                    json!({
                        "role": if m.role == "assistant" { "model" } else { "user" },
                        "parts": [{ "text": m.text }]
                    })
                })
                .collect();
            let payload = json!({
                "system_instruction": { "parts": [{ "text": sys }] },
                "contents": contents,
            });
            let url = format!("{base}/models/{}:generateContent?key={}", cfg.model.trim(), cfg.api_key.trim());
            let mut last_err = String::new();
            let mut resp_opt = None;
            for attempt in 0..3u32 {
                match agent
                    .post(&url)
                    .header("content-type", "application/json")
                    .send_json(&payload)
                {
                    Ok(r) => {
                        resp_opt = Some(r);
                        break;
                    }
                    Err(e) => {
                        let es = e.to_string();
                        last_err = format!("Gemini request failed: {es}");
                        if (es.contains("503") || es.contains("429") || es.contains("500")) && attempt < 2 {
                            std::thread::sleep(std::time::Duration::from_millis(900 * (attempt as u64 + 1)));
                            continue;
                        }
                        return Err(last_err);
                    }
                }
            }
            let mut resp = resp_opt.ok_or(last_err)?;
            let body: Value = resp.body_mut().read_json().map_err(|e| format!("Invalid JSON: {e}"))?;
            body.pointer("/candidates/0/content/parts/0/text")
                .and_then(|v| v.as_str())
                .unwrap_or("(empty response)")
                .to_string()
        }
        _ => {
            // OpenAI, OpenRouter, Groq, DeepSeek, Mistral, xAI, Ollama, OpenCode, Custom OpenAI-compatible
            let mut msgs = vec![json!({ "role": "system", "content": sys })];
            for m in history {
                let role = if m.role == "tool" { "user" } else { m.role.as_str() };
                msgs.push(json!({ "role": role, "content": m.text }));
            }
            let payload = json!({
                "model": cfg.model.trim(),
                "messages": msgs,
            });
            let url = if cfg.provider == AiProvider::OpenCode && !base.ends_with("/v1") {
                format!("{base}/v1/chat/completions")
            } else {
                format!("{base}/chat/completions")
            };
            let mut req = agent.post(&url).header("content-type", "application/json");
            let token = if cfg.provider == AiProvider::OpenCode && !cfg.opencode_token.trim().is_empty() {
                cfg.opencode_token.trim()
            } else {
                cfg.api_key.trim()
            };
            if !token.is_empty() {
                req = req.header("authorization", &format!("Bearer {token}"));
            }
            let mut resp = req
                .send_json(&payload)
                .map_err(|e| format!("{} request failed: {e}", cfg.provider.label()))?;
            let body: Value = resp.body_mut().read_json().map_err(|e| format!("Invalid JSON: {e}"))?;
            body.pointer("/choices/0/message/content")
                .and_then(|v| v.as_str())
                .unwrap_or("(empty response)")
                .to_string()
        }
    };

    let tool_calls = extract_tool_calls(&text);
    Ok(AiReply {
        assistant_text: text,
        tool_calls,
    })
}

impl Editor {
    /// Renders the **RuAI** pill button right beside **MCP** in the top bar.
    pub fn ruai_top_button(&mut self, ui: &mut egui::Ui) {
        let pal = theme::current();
        let connected = self.ruai.cfg.is_connected();
        let busy = self.ruai.pending_rx.is_some();
        let label = "RuAI";
        let galley = ui.painter().layout_no_wrap(
            label.to_string(),
            egui::FontId::proportional(13.0),
            pal.text,
        );
        let w = galley.size().x + 26.0;
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
        let bg = if self.ruai.panel_open {
            pal.tab_active
        } else if resp.hovered() {
            pal.hover
        } else {
            pal.pill_bg
        };
        ui.painter().rect_filled(r, CornerRadius::same(4), bg);
        ui.painter().rect_stroke(
            r,
            CornerRadius::same(4),
            Stroke::new(1.0, if self.ruai.panel_open { pal.accent } else { pal.divider }),
            egui::StrokeKind::Inside,
        );
        let dot_col = if busy {
            pal.warning
        } else if connected {
            Color32::from_rgb(76, 217, 130)
        } else {
            pal.text_dim
        };
        ui.painter()
            .circle_filled(egui::pos2(r.min.x + 10.0, r.center().y), 4.0, dot_col);
        ui.painter().galley(
            egui::pos2(r.min.x + 18.0, r.center().y - galley.size().y * 0.5),
            galley,
            pal.text,
        );
        self.ui_rects.insert("ruai.button", r);
        if resp
            .on_hover_ui(|ui| {
                ui.label(format!(
                    "RuAI Autonomous Agent ({} tools — API Key / OpenCode)",
                    tools::catalog().len()
                ));
            })
            .clicked()
        {
            self.ruai.panel_open = !self.ruai.panel_open;
        }
    }

    /// Polls background RuAI LLM responses and executes returned tool calls on `&mut Editor`.
    pub fn ruai_tick(&mut self, ctx: &egui::Context) {
        let done = match self.ruai.pending_rx.as_ref() {
            Some(rx) => match rx.try_recv() {
                Ok(res) => Some(res),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("RuAI worker disconnected".into())),
            },
            None => None,
        };
        if let Some(res) = done {
            self.ruai.pending_rx = None;
            match res {
                Ok(reply) => {
                    self.ruai.messages.push(ChatMessage {
                        role: "assistant".into(),
                        text: reply.assistant_text,
                    });
                    if self.ruai.cfg.auto_execute_tools && !reply.tool_calls.is_empty() {
                        for (tname, targs) in reply.tool_calls {
                            let out = match exec::execute_tool(self, &tname, &targs) {
                                Ok(v) => {
                                    let raw = serde_json::to_string(&v).unwrap_or_default();
                                    if raw.len() > 420 {
                                        let preview: String = raw.chars().take(420).collect();
                                        format!("Tool `{tname}` OK ({} bytes): {preview}…", raw.len())
                                    } else {
                                        format!("Tool `{tname}` OK: {raw}")
                                    }
                                }
                                Err(e) => format!("Tool `{tname}` Error: {e}"),
                            };
                            self.ruai.messages.push(ChatMessage {
                                role: "tool".into(),
                                text: out,
                            });
                        }
                    }
                    self.ruai.status = None;
                }
                Err(e) => {
                    self.ruai.status = Some(e.clone());
                    self.ruai.messages.push(ChatMessage {
                        role: "assistant".into(),
                        text: format!("Error: {e}"),
                    });
                }
            }
            ctx.request_repaint();
        }
    }

    /// Floating RuAI panel anchored beneath the top-bar `RuAI` button.
    pub fn ruai_windows(&mut self, ctx: &egui::Context) {
        if !self.ruai.panel_open {
            return;
        }
        let pal = theme::current();
        let mut open = self.ruai.panel_open;
        let anchor = self
            .ui_rects
            .get("ruai.button")
            .map(|r| egui::pos2(r.max.x, r.max.y + 4.0))
            .unwrap_or_else(|| egui::pos2(ctx.content_rect().max.x - 16.0, 64.0));
        let screen = ctx.content_rect();
        let max_w = (screen.width() - 16.0).max(200.0).min(480.0);
        let max_h = (screen.height() - 64.0).max(160.0).min(580.0);

        let mut send_prompt: Option<String> = None;
        let mut quick_tool: Option<String> = None;

        egui::Window::new(format!("RuAI ({} Tools)", tools::catalog().len()))
            .id(egui::Id::new("ruai_panel"))
            .order(egui::Order::Foreground)
            .constrain_to(screen)
            .collapsible(false)
            .pivot(egui::Align2::RIGHT_TOP)
            .default_pos(anchor)
            .default_width(max_w.min(420.0))
            .max_width(max_w)
            .max_height(max_h)
            .resizable(true)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for (t, lbl) in [
                        (PanelTab::Chat, "Agent Chat"),
                        (PanelTab::Login, "API Key / OpenCode"),
                        (PanelTab::Tools, &format!("Tools ({})", tools::catalog().len())),
                    ] {
                        if ui.selectable_label(self.ruai.tab == t, lbl).clicked() {
                            self.ruai.tab = t;
                        }
                    }
                });
                ui.separator();

                match self.ruai.tab {
                    PanelTab::Login => {
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            ui.label(
                                RichText::new("Connect any AI model in the world via API Key, Ollama, or OpenCode login. Credentials are stored privately on-device (0600) and never logged.")
                                    .small()
                                    .color(pal.text_muted),
                            );
                            ui.add_space(6.0);
                            egui::Grid::new("ruai_login_grid")
                                .num_columns(2)
                                .spacing(Vec2::new(8.0, 6.0))
                                .show(ui, |ui| {
                                    ui.label("Provider");
                                    let prev = self.ruai.cfg.provider;
                                    egui::ComboBox::from_id_salt("ruai_provider_combo")
                                        .selected_text(self.ruai.cfg.provider.label())
                                        .show_ui(ui, |ui| {
                                            for p in AiProvider::ALL {
                                                ui.selectable_value(&mut self.ruai.cfg.provider, p, p.label());
                                            }
                                        });
                                    if self.ruai.cfg.provider != prev {
                                        self.ruai.cfg.base_url = self.ruai.cfg.provider.default_base_url().to_string();
                                        self.ruai.cfg.model = self.ruai.cfg.provider.default_model().to_string();
                                    }
                                    ui.end_row();

                                    ui.label("Base URL");
                                    ui.add(egui::TextEdit::singleline(&mut self.ruai.cfg.base_url).desired_width(220.0));
                                    ui.end_row();

                                    ui.label("Model ID");
                                    ui.add(egui::TextEdit::singleline(&mut self.ruai.cfg.model).desired_width(220.0));
                                    ui.end_row();

                                    if self.ruai.cfg.provider == AiProvider::OpenCode {
                                        ui.label("OpenCode Token");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.ruai.cfg.opencode_token)
                                                .password(!self.ruai.reveal_key)
                                                .hint_text("Optional (blank for local 127.0.0.1:4096)")
                                                .desired_width(220.0),
                                        );
                                        ui.end_row();
                                    } else {
                                        ui.label("API Key");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.ruai.cfg.api_key)
                                                .password(!self.ruai.reveal_key)
                                                .hint_text(if self.ruai.cfg.provider.needs_key() {
                                                    "Paste API key..."
                                                } else {
                                                    "Optional for local Ollama"
                                                })
                                                .desired_width(220.0),
                                        );
                                        ui.end_row();
                                    }
                                });

                            ui.checkbox(&mut self.ruai.reveal_key, "Reveal Key / Token");
                            ui.checkbox(&mut self.ruai.cfg.auto_execute_tools, "Auto-execute Studio tools");
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if ui.button("Save & Connect").clicked() {
                                    match self.ruai.cfg.save() {
                                        Ok(()) => {
                                            self.ruai.status = Some("Saved credentials securely.".into());
                                            if self.ruai.cfg.is_connected() {
                                                self.ruai.tab = PanelTab::Chat;
                                            }
                                        }
                                        Err(e) => self.ruai.status = Some(e),
                                    }
                                }
                                if ui.button("Import OpenCode Auth").clicked() {
                                    let oc_path = rustudio_core::paths::config()
                                        .join("opencode")
                                        .join("auth.json");
                                    if let Ok(raw) = std::fs::read_to_string(&oc_path) {
                                        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                                            if let Some(tok) = v
                                                .pointer("/token")
                                                .or_else(|| v.pointer("/apiKey"))
                                                .and_then(|x| x.as_str())
                                            {
                                                self.ruai.cfg.provider = AiProvider::OpenCode;
                                                self.ruai.cfg.opencode_token = tok.to_string();
                                                self.ruai.status = Some("Imported OpenCode token.".into());
                                            } else {
                                                self.ruai.status = Some("OpenCode auth.json found but no token field.".into());
                                            }
                                        }
                                    } else {
                                        self.ruai.cfg.provider = AiProvider::OpenCode;
                                        self.ruai.cfg.base_url = AiProvider::OpenCode.default_base_url().to_string();
                                        self.ruai.status = Some("Configured for local OpenCode server (127.0.0.1:4096).".into());
                                    }
                                }
                            });
                            if let Some(st) = &self.ruai.status {
                                ui.add_space(4.0);
                                ui.label(RichText::new(st).small().color(pal.accent));
                            }
                        });
                    }
                    PanelTab::Tools => {
                        ui.horizontal(|ui| {
                            ui.label("Search:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.ruai.tool_search)
                                    .hint_text("anim, smartbone, terrain, gui, spawn...")
                                    .desired_width(220.0),
                            );
                        });
                        ui.label(
                            RichText::new("Studio Settings, Renderer & Graphics are strictly excluded by policy.")
                                .small()
                                .color(pal.text_muted),
                        );
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .max_height((max_h - 120.0).max(120.0))
                            .show(ui, |ui| {
                                for t in tools::search_tools(None, &self.ruai.tool_search, 60) {
                                    ui.horizontal(|ui| {
                                        if ui.small_button("Run").clicked() {
                                            quick_tool = Some(t.name.clone());
                                        }
                                        ui.label(RichText::new(&t.name).strong().monospace().size(11.5));
                                        ui.label(RichText::new(&t.summary).small().color(pal.text_muted));
                                    });
                                }
                            });
                    }
                    PanelTab::Chat => {
                        let chat_h = (max_h - 135.0).max(120.0);
                        egui::ScrollArea::vertical()
                            .max_height(chat_h)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                for msg in &self.ruai.messages {
                                    let (prefix, col) = match msg.role.as_str() {
                                        "user" => ("You", pal.accent),
                                        "tool" => ("Tool", Color32::from_rgb(120, 220, 160)),
                                        _ => ("RuAI", pal.text),
                                    };
                                    ui.label(RichText::new(prefix).strong().small().color(col));
                                    ui.label(RichText::new(&msg.text).size(12.0));
                                    ui.add_space(4.0);
                                }
                            });
                        ui.separator();
                        let busy = self.ruai.pending_rx.is_some();
                        ui.horizontal(|ui| {
                            let enter = ui
                                .add(
                                    egui::TextEdit::singleline(&mut self.ruai.input)
                                        .hint_text(if self.ruai.cfg.is_connected() {
                                            "Ask RuAI to build, script, animate, add Smart Bones..."
                                        } else {
                                            "Connect API Key or OpenCode in the Login tab first..."
                                        })
                                        .desired_width((max_w - 110.0).max(140.0)),
                                )
                                .lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if ui.add_enabled(!busy && !self.ruai.input.trim().is_empty(), egui::Button::new(if busy { "..." } else { "Send" })).clicked()
                                || (enter && !busy && !self.ruai.input.trim().is_empty())
                            {
                                send_prompt = Some(std::mem::take(&mut self.ruai.input));
                            }
                        });
                    }
                }
            });

        self.ruai.panel_open = open;

        if let Some(tname) = quick_tool {
            let out = match exec::execute_tool(self, &tname, &json!({})) {
                Ok(v) => {
                    let raw = serde_json::to_string(&v).unwrap_or_default();
                    if raw.len() > 420 {
                        let preview: String = raw.chars().take(420).collect();
                        format!("Tool `{tname}` OK ({} bytes): {preview}…", raw.len())
                    } else {
                        format!("Tool `{tname}` OK: {raw}")
                    }
                }
                Err(e) => format!("Tool `{tname}` Error: {e}"),
            };
            self.ruai.messages.push(ChatMessage { role: "tool".into(), text: out });
            self.ruai.tab = PanelTab::Chat;
        }

        if let Some(prompt) = send_prompt {
            if !self.ruai.cfg.is_connected() {
                self.ruai.tab = PanelTab::Login;
                self.ruai.status = Some("Enter an API key or connect OpenCode first.".into());
                return;
            }
            self.ruai.messages.push(ChatMessage { role: "user".into(), text: prompt });
            let cfg = self.ruai.cfg.clone();
            let hist = self.ruai.messages.clone();
            let (tx, rx) = mpsc::channel();
            let ctx_clone = ctx.clone();
            self.ruai.pending_rx = Some(rx);
            std::thread::spawn(move || {
                let res = call_provider(&cfg, &hist);
                let _ = tx.send(res);
                ctx_clone.request_repaint();
            });
        }
    }
}
