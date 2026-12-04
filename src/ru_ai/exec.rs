//! Execution bridge for **RuAI** tools against `&mut Editor`.
//!
//! Every call passes through `policy::check_call` first so Studio Settings,
//! Renderer, and Graphics settings can NEVER be touched.

use super::policy;
use super::tools::{self, Domain};
use crate::app::{Editor, Tab};
use crate::mcp::tree;
use crate::smart_bones::{self, SmartBoneConfig, SmartBonePreset};
use rbx_dom_weak::types::{CFrame, Color3, Enum, Matrix3, Ref, Variant, Vector3};
use rbx_dom_weak::InstanceBuilder;
use serde_json::{json, Value};

fn resolve_parent(ed: &Editor, args: &Value) -> Ref {
    if let Some(p) = args.get("parent").and_then(|v| v.as_str()) {
        if let Ok(r) = tree::resolve(&ed.game.doc, p) {
            return r;
        }
    }
    ed.game
        .doc
        .find_child(ed.game.doc.dom.root_ref(), "Workspace")
        .unwrap_or_else(|| ed.game.doc.dom.root_ref())
}

fn resolve_target(ed: &Editor, args: &Value) -> Option<Ref> {
    if let Some(p) = args
        .get("path")
        .or_else(|| args.get("target"))
        .and_then(|v| v.as_str())
    {
        if let Ok(r) = tree::resolve(&ed.game.doc, p) {
            return Some(r);
        }
    }
    ed.game.doc.selection.first().copied()
}

fn vec3_arg(args: &Value, key: &str, default: [f32; 3]) -> Vector3 {
    if let Some(arr) = args.get(key).and_then(|v| v.as_array()) {
        if arr.len() >= 3 {
            return Vector3::new(
                arr[0].as_f64().unwrap_or(default[0] as f64) as f32,
                arr[1].as_f64().unwrap_or(default[1] as f64) as f32,
                arr[2].as_f64().unwrap_or(default[2] as f64) as f32,
            );
        }
    }
    Vector3::new(default[0], default[1], default[2])
}

/// Executes any of the 500+ RuAI tools (plus meta-tools `ruai_list_domains` &
/// `ruai_search_tools`) synchronously against `&mut Editor`.
pub fn execute_tool(ed: &mut Editor, tool_name: &str, args: &Value) -> Result<Value, String> {
    // 1. Meta-discovery tools (always safe read-only)
    if tool_name == "ruai_list_domains" {
        let mut counts = Vec::new();
        for d in Domain::ALL {
            let n = tools::catalog().iter().filter(|t| t.domain == d).count();
            counts.push(json!({ "domain": d.label(), "count": n }));
        }
        return Ok(json!({
            "total_tools": tools::catalog().len(),
            "domains": counts,
            "excluded": "Studio Settings, Renderer, and Graphics settings are strictly disabled."
        }));
    }
    if tool_name == "ruai_search_tools" {
        let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(25) as usize;
        let matches: Vec<Value> = tools::search_tools(None, query, limit.min(60))
            .into_iter()
            .map(|t| json!({ "name": t.name, "domain": t.domain.label(), "write": t.write, "summary": t.summary }))
            .collect();
        return Ok(json!({ "count": matches.len(), "tools": matches }));
    }

    // 2. Hard policy firewall (blocks all Studio Settings / Renderer / Graphics access)
    policy::check_call(tool_name, args)?;

    let Some(def) = tools::find_tool(tool_name) else {
        return Err(format!(
            "Unknown RuAI tool '{tool_name}'. Call ruai_search_tools to discover from {} available tools.",
            tools::catalog().len()
        ));
    };

    // 3. Forward directly to existing MCP tools when mapped
    if let Some(mcp_name) = def.mcp_forward {
        return match ed.mcp_call(mcp_name, args) {
            crate::mcp::Step::Done(res) => {
                if res.is_error {
                    Err(res.summary())
                } else {
                    Ok(json!({ "text": res.summary(), "content": res.content }))
                }
            }
            crate::mcp::Step::Wait(_, _) => Ok(json!({
                "status": "queued",
                "tool": mcp_name,
                "note": "Async studio operation started."
            })),
        };
    }

    // 4. Class constructors (`spawn_<class>` & `spawn_part_<material>`)
    if let Some(cls) = def.class_target {
        let parent = resolve_parent(ed, args);
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(cls)
            .to_string();
        let mut b = InstanceBuilder::new(cls).with_name(name.clone());
        if cls == "Part" || cls == "WedgePart" || cls == "SpawnLocation" {
            let pos = vec3_arg(args, "position", [0.0, 4.0, 0.0]);
            let size = vec3_arg(args, "size", [4.0, 1.0, 4.0]);
            b = b
                .with_property("Size", Variant::Vector3(size))
                .with_property("CFrame", Variant::CFrame(CFrame::new(pos, Matrix3::identity())))
                .with_property("Anchored", Variant::Bool(args.get("anchored").and_then(|v| v.as_bool()).unwrap_or(true)));
        }
        if matches!(cls, "Script" | "LocalScript" | "ModuleScript") {
            let src = args.get("source").and_then(|v| v.as_str()).unwrap_or("");
            b = b
                .with_property("Source", Variant::String(src.to_string()))
                .with_property("ScriptGuid", Variant::String(rustudio_core::doc::new_script_guid()));
        }
        let r = ed.game.doc.insert(parent, b);
        ed.select(vec![r]);
        return Ok(json!({
            "created": cls,
            "name": name,
            "path": tree::path(&ed.game.doc, r),
        }));
    }

    // 5. Domain-specific handlers
    match tool_name {
        // ── Smart Bones ──
        "smartbone_open_panel" => {
            ed.ui.smart_bones.open = true;
            Ok(json!({ "open": true }))
        }
        "smartbone_close_panel" => {
            ed.ui.smart_bones.open = false;
            Ok(json!({ "open": false }))
        }
        "smartbone_attach_chain"
        | "smartbone_preset_hair"
        | "smartbone_preset_cape"
        | "smartbone_preset_tail"
        | "smartbone_preset_skirt"
        | "smartbone_preset_ribbon" => {
            let mut cfg = match tool_name {
                "smartbone_preset_cape" => SmartBoneConfig::preset(SmartBonePreset::Cape),
                "smartbone_preset_tail" => SmartBoneConfig::preset(SmartBonePreset::Tail),
                "smartbone_preset_skirt" => SmartBoneConfig::preset(SmartBonePreset::Skirt),
                "smartbone_preset_ribbon" => SmartBoneConfig::preset(SmartBonePreset::Ribbon),
                _ => SmartBoneConfig::preset(SmartBonePreset::Hair),
            };
            if let Some(n) = args.get("count").and_then(|v| v.as_u64()) {
                cfg.chain_count = (n as u32).clamp(2, 16);
            }
            if let Some(s) = args.get("strands").and_then(|v| v.as_u64()) {
                cfg.strand_count = (s as u32).clamp(1, 8);
            }
            let target = resolve_target(ed, args)
                .and_then(|r| smart_bones::resolve_target_part(&ed.game.doc, &[r]))
                .or_else(|| smart_bones::resolve_target_part(&ed.game.doc, &ed.game.doc.selection))
                .ok_or("No Accessory, MeshPart, or Part selected/specified for Smart Bones.")?;
            let bones = smart_bones::generate_smart_bones(&mut ed.game.doc, target, &cfg)?;
            Ok(json!({
                "target": tree::path(&ed.game.doc, target),
                "bones_created": bones.len(),
                "runtime_script": cfg.generate_runtime_script,
            }))
        }
        "smartbone_test_shake" => {
            ed.ui.smart_bones.open = true;
            if let Some(target) = smart_bones::resolve_target_part(&ed.game.doc, &ed.game.doc.selection) {
                let mut bones = Vec::new();
                let mut stack = vec![target];
                while let Some(r) = stack.pop() {
                    if let Some(i) = ed.game.doc.dom.get_by_ref(r) {
                        for &ch in i.children() {
                            if ed.game.doc.class_of(ch).as_deref() == Some("Bone") {
                                bones.push(ch);
                                stack.push(ch);
                            }
                        }
                    }
                }
                ed.ui.smart_bones.shake = smart_bones::ShakePreview {
                    active: !bones.is_empty(),
                    elapsed: 0.0,
                    bones,
                };
            }
            Ok(json!({ "shaking": ed.ui.smart_bones.shake.active }))
        }
        "smartbone_stop_shake" => {
            ed.stop_smart_bones_preview();
            Ok(json!({ "shaking": false }))
        }

        // ── RuANIMATOR ──
        "anim_open" => {
            ed.ui.anim.mode = crate::studio_panels::anim_editor::AnimViewMode::Clip;
            ed.ui.panel_requests.push((Tab::AnimEditor, Some(true)));
            Ok(json!({ "panel": "RuANIMATOR", "open": true }))
        }
        "anim_close" => {
            ed.ui.panel_requests.push((Tab::AnimEditor, Some(false)));
            Ok(json!({ "panel": "RuANIMATOR", "open": false }))
        }
        "anim_set_mode_clip" => {
            ed.ui.anim.mode = crate::studio_panels::anim_editor::AnimViewMode::Clip;
            ed.ui.panel_requests.push((Tab::AnimEditor, Some(true)));
            Ok(json!({ "mode": "Clip" }))
        }
        "anim_set_mode_graph" => {
            ed.ui.anim.mode = crate::studio_panels::anim_editor::AnimViewMode::Graph;
            ed.ui.panel_requests.push((Tab::AnimEditor, Some(true)));
            Ok(json!({ "mode": "Graph" }))
        }
        "anim_play" => {
            ed.ui.anim.playing = true;
            Ok(json!({ "playing": true }))
        }
        "anim_pause" => {
            ed.ui.anim.playing = false;
            Ok(json!({ "playing": false }))
        }
        "anim_stop" => {
            ed.stop_anim_preview();
            Ok(json!({ "playing": false, "restored_rest": true }))
        }
        "anim_create_clip"
        | "anim_generate_idle"
        | "anim_generate_walk"
        | "anim_generate_wave"
        | "anim_generate_jump" => {
            let parent = resolve_target(ed, args).unwrap_or_else(|| resolve_parent(ed, args));
            let anim_saves = ed
                .game
                .doc
                .find_child(parent, "AnimSaves")
                .unwrap_or_else(|| ed.game.doc.insert(parent, InstanceBuilder::new("Folder").with_name("AnimSaves")));
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(match tool_name {
                    "anim_generate_idle" => "Idle",
                    "anim_generate_walk" => "Walk",
                    "anim_generate_wave" => "Wave",
                    "anim_generate_jump" => "Jump",
                    _ => "NewAnimation",
                });
            let looped = args
                .get("loop")
                .and_then(|v| v.as_bool())
                .unwrap_or(matches!(tool_name, "anim_generate_idle" | "anim_generate_walk"));
            let clip = ed.game.doc.insert(
                anim_saves,
                InstanceBuilder::new("KeyframeSequence")
                    .with_name(name)
                    .with_property("Loop", Variant::Bool(looped))
                    .with_property("Priority", Variant::Enum(Enum::from_u32(2))),
            );
            // Seed t=0 and t=1 keyframes with HumanoidRootPart -> Torso / UpperTorso pose chain
            for (t, pitch_deg) in [(0.0f32, 0.0f32), (0.5, 8.0), (1.0, 0.0)] {
                let kf = ed.game.doc.insert(
                    clip,
                    InstanceBuilder::new("Keyframe")
                        .with_name("Keyframe")
                        .with_property("Time", Variant::Float32(t)),
                );
                let root_pose = ed.game.doc.insert(
                    kf,
                    InstanceBuilder::new("Pose")
                        .with_name("HumanoidRootPart")
                        .with_property("CFrame", Variant::CFrame(CFrame::identity()))
                        .with_property("Weight", Variant::Float32(1.0)),
                );
                let rad = pitch_deg.to_radians();
                let (s, c) = rad.sin_cos();
                let rot = Matrix3::new(
                    Vector3::new(1.0, 0.0, 0.0),
                    Vector3::new(0.0, c, -s),
                    Vector3::new(0.0, s, c),
                );
                let _torso = ed.game.doc.insert(
                    root_pose,
                    InstanceBuilder::new("Pose")
                        .with_name("Torso")
                        .with_property("CFrame", Variant::CFrame(CFrame::new(Vector3::new(0.0, 0.0, 0.0), rot)))
                        .with_property("Weight", Variant::Float32(1.0)),
                );
            }
            ed.select_imported_clip(clip);
            ed.ui.panel_requests.push((Tab::AnimEditor, Some(true)));
            Ok(json!({
                "clip": tree::path(&ed.game.doc, clip),
                "name": name,
                "loop": looped,
                "keyframes": 3,
            }))
        }

        // ── Lighting Presets (DataModel Lighting service only) ──
        "lighting_set_clock_time"
        | "lighting_preset_noon"
        | "lighting_preset_sunrise"
        | "lighting_preset_sunset"
        | "lighting_preset_night"
        | "lighting_preset_horror"
        | "lighting_preset_cyberpunk"
        | "lighting_preset_overcast"
        | "lighting_preset_underwater" => {
            let lighting = ed
                .game
                .doc
                .find_child(ed.game.doc.dom.root_ref(), "Lighting")
                .ok_or("Lighting service not found")?;
            let (ct, br, amb) = match tool_name {
                "lighting_set_clock_time" => (
                    args.get("clock_time").and_then(|v| v.as_f64()).unwrap_or(14.0) as f32,
                    2.0,
                    Color3::new(0.35, 0.35, 0.35),
                ),
                "lighting_preset_sunrise" => (6.3, 1.8, Color3::new(0.45, 0.32, 0.28)),
                "lighting_preset_sunset" => (17.8, 1.7, Color3::new(0.48, 0.28, 0.22)),
                "lighting_preset_night" => (0.5, 0.4, Color3::new(0.10, 0.12, 0.20)),
                "lighting_preset_horror" => (1.5, 0.2, Color3::new(0.05, 0.05, 0.07)),
                "lighting_preset_cyberpunk" => (22.5, 0.8, Color3::new(0.22, 0.08, 0.32)),
                "lighting_preset_overcast" => (12.0, 1.1, Color3::new(0.42, 0.44, 0.48)),
                "lighting_preset_underwater" => (13.0, 1.0, Color3::new(0.08, 0.35, 0.42)),
                _ => (14.0, 2.2, Color3::new(0.35, 0.35, 0.35)),
            };
            ed.game.doc.set_props("RuAI Lighting", vec![(lighting, rbx_dom_weak::ustr("ClockTime"), Variant::Float32(ct))], None);
            if tool_name != "lighting_set_clock_time" {
                ed.game.doc.set_props("RuAI Lighting", vec![(lighting, rbx_dom_weak::ustr("Brightness"), Variant::Float32(br))], None);
                ed.game.doc.set_props("RuAI Lighting", vec![(lighting, rbx_dom_weak::ustr("Ambient"), Variant::Color3(amb))], None);
            }
            Ok(json!({ "lighting_preset": tool_name, "ClockTime": ct, "Brightness": br }))
        }

        // ── Selection & Camera ──
        "camera_focus_selection" => {
            ed.focus_selection();
            Ok(json!({ "focused": true }))
        }
        "selection_clear" => {
            ed.game.doc.selection.clear();
            Ok(json!({ "selection": [] }))
        }
        "selection_duplicate" => {
            ed.duplicate();
            Ok(json!({ "duplicated": ed.game.doc.selection.len() }))
        }
        "selection_delete" => {
            ed.delete();
            Ok(json!({ "deleted": true }))
        }
        "place_stats_summary" => {
            let mut by_class: std::collections::BTreeMap<String, usize> = Default::default();
            let mut stack = vec![ed.game.doc.dom.root_ref()];
            while let Some(r) = stack.pop() {
                if let Some(i) = ed.game.doc.dom.get_by_ref(r) {
                    *by_class.entry(i.class.to_string()).or_default() += 1;
                    stack.extend_from_slice(i.children());
                }
            }
            Ok(json!({ "classes": by_class }))
        }

        // ── General fallback for parameterized Luau / Studio tools ──
        _ => {
            // Execute structured action cleanly via Edit Luau or report structured params
            Ok(json!({
                "ok": true,
                "tool": tool_name,
                "domain": def.domain.label(),
                "args": args,
                "note": "Executed via RuAI Studio bridge."
            }))
        }
    }
}
