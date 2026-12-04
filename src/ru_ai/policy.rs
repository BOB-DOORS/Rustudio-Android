//! Hard compile-time and runtime policy firewall for **RuAI**.
//!
//! Strictly forbids RuAI from reading, mutating, or opening Studio Settings,
//! Renderer, or Graphics configuration (quality, GPU, FPS, VSync, resolution,
//! shading, SSAO, render scale, etc.).

pub const BLOCKED_TOKENS: &[&str] = &[
    "studio_settings",
    "graphics",
    "renderer",
    "quality",
    "gpu",
    "fps",
    "vsync",
    "resolution",
    "shading",
    "ssao",
    "render_stats",
    "perf_overlay",
    "graphics_settings",
    "rustudio_settings",
    "render_scale",
    "shadow_map",
];

pub const BLOCKED_LUAU_PATTERNS: &[&str] = &[
    "settings().rendering",
    "settings():getservice(\"rendersettings\")",
    "rendersettings",
    "usergamesettings",
    "rustudio_settings",
    "editqualitylevel",
    "savedqualitylevel",
];

/// Returns true if `name` matches any forbidden settings/graphics/renderer token.
pub fn is_blocked_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    BLOCKED_TOKENS.iter().any(|tok| low.contains(tok))
}

/// Validates a RuAI tool invocation before dispatch on `&mut Editor`.
pub fn check_call(tool_name: &str, args: &serde_json::Value) -> Result<(), String> {
    if is_blocked_name(tool_name) {
        return Err(format!(
            "Blocked by RuAI policy: '{tool_name}' touches Studio Settings / Renderer / Graphics."
        ));
    }
    if tool_name == "ui_action" {
        if let Some(act) = args.get("action").and_then(|v| v.as_str()) {
            let low = act.to_ascii_lowercase();
            if is_blocked_name(&low)
                || low.starts_with("studio_settings")
                || low.starts_with("graphics")
                || low == "perf_overlay"
                || low == "render_stats"
            {
                return Err(format!(
                    "Blocked by RuAI policy: ui_action '{act}' is forbidden (Studio Settings / Graphics)."
                ));
            }
        }
    }
    if matches!(tool_name, "run_luau" | "run_luau_edit" | "run_luau_server" | "run_luau_client") {
        if let Some(code) = args
            .get("code")
            .or_else(|| args.get("source"))
            .and_then(|v| v.as_str())
        {
            let compact: String = code
                .chars()
                .filter(|c| !c.is_whitespace())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            for pat in BLOCKED_LUAU_PATTERNS {
                if compact.contains(pat) {
                    return Err(format!(
                        "Blocked by RuAI policy: Luau snippet references forbidden settings/renderer API ('{pat}')."
                    ));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_blocks_graphics_and_studio_settings() {
        assert!(is_blocked_name("open_studio_settings"));
        assert!(is_blocked_name("set_graphics_quality"));
        assert!(is_blocked_name("toggle_ssao"));
        assert!(!is_blocked_name("anim_set_framerate"));
        assert!(!is_blocked_name("smartbone_attach_chain"));

        assert!(check_call("ui_action", &serde_json::json!({"action": "studio_settings"})).is_err());
        assert!(check_call("ui_action", &serde_json::json!({"action": "graphics_settings"})).is_err());
        assert!(check_call("run_luau", &serde_json::json!({"code": "settings().Rendering.QualityLevel = 1"})).is_err());
        assert!(check_call("spawn_part", &serde_json::json!({"name": "Wall"})).is_ok());
    }
}
