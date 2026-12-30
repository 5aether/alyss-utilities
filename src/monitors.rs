//! Login screen monitor configuration for the Mandara greeter.
//!
//! This module mirrors `/usr/libexec/alyss/configure-greeter-monitors.sh`:
//! it reads the current Niri outputs, parses the existing greeter KDL file and
//! generates the same KDL the script writes to `/etc/skel/.config/niri/greeter.kdl`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::sysutil::which;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Vrr {
    Off,
    Always,
    OnDemand,
}

impl Vrr {
    pub(crate) fn short(self) -> &'static str {
        match self {
            Vrr::Off => "off",
            Vrr::Always => "on",
            Vrr::OnDemand => "on-demand",
        }
    }

    pub(crate) fn desc(self) -> &'static str {
        match self {
            Vrr::Off => "off",
            Vrr::Always => "always on",
            Vrr::OnDemand => "on demand (only for VRR windows)",
        }
    }
}

/// Settings of one greeter output block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Monitor {
    pub(crate) name: String,
    pub(crate) enabled: bool,
    /// Empty means automatic.
    pub(crate) mode: String,
    pub(crate) mode_custom: bool,
    pub(crate) modeline: String,
    /// Empty means automatic.
    pub(crate) scale: String,
    /// Empty means the default (normal).
    pub(crate) transform: String,
    pub(crate) pos_x: String,
    pub(crate) pos_y: String,
    pub(crate) focus: bool,
    pub(crate) vrr: Vrr,
    pub(crate) backdrop: String,
}

impl Monitor {
    pub(crate) fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            enabled: true,
            mode: String::new(),
            mode_custom: false,
            modeline: String::new(),
            scale: String::new(),
            transform: String::new(),
            pos_x: String::new(),
            pos_y: String::new(),
            focus: false,
            vrr: Vrr::Off,
            backdrop: String::new(),
        }
    }

    pub(crate) fn from_live(live: &LiveOutput, focus: bool) -> Self {
        Self {
            name: live.name.clone(),
            enabled: true,
            mode: live.current_mode.clone(),
            mode_custom: live.current_custom,
            modeline: String::new(),
            scale: live.scale.clone(),
            transform: live.transform.clone(),
            pos_x: live.x.clone(),
            pos_y: live.y.clone(),
            focus,
            vrr: if live.vrr_enabled {
                Vrr::Always
            } else {
                Vrr::Off
            },
            backdrop: String::new(),
        }
    }

    pub(crate) fn mode_desc(&self) -> String {
        if self.mode.is_empty() {
            "auto".to_string()
        } else if self.mode_custom {
            format!("custom {}", self.mode)
        } else {
            self.mode.clone()
        }
    }

    pub(crate) fn scale_desc(&self) -> String {
        if self.scale.is_empty() {
            "auto".to_string()
        } else {
            self.scale.clone()
        }
    }

    pub(crate) fn transform_desc(&self) -> String {
        if self.transform.is_empty() {
            "normal".to_string()
        } else {
            self.transform.clone()
        }
    }

    pub(crate) fn position_desc(&self) -> String {
        if !self.pos_x.is_empty() && !self.pos_y.is_empty() {
            format!("x={} y={}", self.pos_x, self.pos_y)
        } else {
            "auto".to_string()
        }
    }

    pub(crate) fn backdrop_desc(&self) -> String {
        if self.backdrop.is_empty() {
            "auto".to_string()
        } else {
            self.backdrop.clone()
        }
    }

    pub(crate) fn modeline_desc(&self) -> String {
        if self.modeline.is_empty() {
            "none".to_string()
        } else {
            "custom".to_string()
        }
    }

    /// Short summary shown under the monitor name, like the script does.
    pub(crate) fn summary(&self) -> String {
        if !self.enabled {
            return "off".to_string();
        }
        let mut parts = format!(
            "mode {} · scale {} · {} · {}",
            self.mode_desc(),
            self.scale_desc(),
            self.transform_desc(),
            self.position_desc()
        );
        if self.focus {
            parts.push_str(" · focus");
        }
        parts.push_str(&format!(" · vrr {}", self.vrr.short()));
        if !self.backdrop.is_empty() {
            parts.push_str(&format!(" · backdrop {}", self.backdrop));
        }
        if !self.modeline.is_empty() {
            parts.push_str(" · modeline");
        }
        parts
    }
}

// ---------------------------------------------------------------------------
// Live Niri outputs
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveMode {
    pub(crate) mode: String,
    pub(crate) preferred: bool,
    pub(crate) current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveOutput {
    pub(crate) name: String,
    pub(crate) make: String,
    pub(crate) model: String,
    pub(crate) serial: String,
    pub(crate) vrr_supported: bool,
    pub(crate) current_mode: String,
    pub(crate) current_custom: bool,
    pub(crate) scale: String,
    pub(crate) transform: String,
    pub(crate) x: String,
    pub(crate) y: String,
    pub(crate) vrr_enabled: bool,
    pub(crate) modes: Vec<LiveMode>,
}

impl LiveOutput {
    pub(crate) fn meta(&self) -> String {
        let make = self.make.trim();
        let model = self.model.trim();
        match (make.is_empty(), model.is_empty()) {
            (true, true) => String::new(),
            (false, true) => make.to_string(),
            (true, false) => model.to_string(),
            (false, false) => format!("{make} {model}"),
        }
    }

    pub(crate) fn current_desc(&self) -> String {
        let x = if self.x.is_empty() { "auto" } else { &self.x };
        let y = if self.y.is_empty() { "auto" } else { &self.y };
        let mode = if self.current_mode.is_empty() {
            "auto"
        } else {
            &self.current_mode
        };
        let scale = if self.scale.is_empty() {
            "auto"
        } else {
            &self.scale
        };
        let transform = if self.transform.is_empty() {
            "normal"
        } else {
            &self.transform
        };
        format!("mode {mode} · scale {scale} · {transform} · position {x},{y}")
    }
}

fn num_str(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                if f.fract() == 0.0 {
                    format!("{}", f as i64)
                } else {
                    format!("{f}")
                }
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

fn map_transform(value: &str) -> String {
    match value {
        "normal" => "normal",
        "rotate90" | "90" => "90",
        "rotate180" | "180" => "180",
        "rotate270" | "270" => "270",
        "flipped" => "flipped",
        "flipped90" | "flipped-90" => "flipped-90",
        "flipped180" | "flipped-180" => "flipped-180",
        "flipped270" | "flipped-270" => "flipped-270",
        _ => "normal",
    }
    .to_string()
}

fn format_live_mode(mode: &Value) -> String {
    let width = mode
        .get("width")
        .and_then(Value::as_u64)
        .or_else(|| mode.get("width").and_then(Value::as_i64).map(|v| v as u64))
        .unwrap_or(0);
    let height = mode
        .get("height")
        .and_then(Value::as_u64)
        .or_else(|| mode.get("height").and_then(Value::as_i64).map(|v| v as u64))
        .unwrap_or(0);
    let rate = mode
        .get("refresh_rate")
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
        / 1000.0;
    format!("{width}x{height}@{rate:.3}")
}

/// Parse `niri msg -j outputs`. The focused output gets the focus flag.
pub(crate) fn parse_live_outputs(json: &str, focused: &str) -> Vec<LiveOutput> {
    if json.trim().is_empty() || json.trim() == "{}" {
        return Vec::new();
    }
    let Ok(data) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(obj) = data.as_object() else {
        return Vec::new();
    };
    let mut names: Vec<&String> = obj.keys().collect();
    names.sort();
    let mut live = Vec::new();
    for name in names {
        let Some(info) = obj.get(name) else { continue };
        let modes_raw = info
            .get("modes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let cur_idx = info
            .get("current_mode")
            .and_then(Value::as_u64)
            .map(|v| v as usize);
        let current_mode = cur_idx
            .and_then(|idx| modes_raw.get(idx))
            .map(format_live_mode)
            .unwrap_or_default();
        let logical = info.get("logical");
        let scale = num_str(logical.and_then(|l| l.get("scale")));
        let transform_raw = logical
            .and_then(|l| l.get("transform"))
            .and_then(Value::as_str)
            .unwrap_or("Normal")
            .to_lowercase();
        let transform = map_transform(&transform_raw);
        let x = num_str(logical.and_then(|l| l.get("x")));
        let y = num_str(logical.and_then(|l| l.get("y")));

        let mut modes: Vec<LiveMode> = Vec::new();
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (idx, mode) in modes_raw.iter().enumerate() {
            let text = format_live_mode(mode);
            let preferred = mode
                .get("is_preferred")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let current = cur_idx == Some(idx);
            if let Some(&pos) = seen.get(&text) {
                modes[pos].preferred |= preferred;
                modes[pos].current |= current;
            } else {
                seen.insert(text.clone(), modes.len());
                modes.push(LiveMode {
                    mode: text,
                    preferred,
                    current,
                });
            }
        }

        live.push(LiveOutput {
            name: name.clone(),
            make: info
                .get("make")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            model: info
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            serial: info
                .get("serial")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            vrr_supported: info
                .get("vrr_supported")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            current_mode,
            current_custom: info
                .get("is_custom_mode")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            scale,
            transform,
            x,
            y,
            vrr_enabled: info
                .get("vrr_enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            modes,
        });
    }
    let _ = focused;
    live
}

pub(crate) fn focused_output_name() -> String {
    if which("niri").is_none() {
        return String::new();
    }
    let Ok(out) = Command::new("niri")
        .args(["msg", "-j", "focused-output"])
        .stdin(Stdio::null())
        .output()
    else {
        return String::new();
    };
    if !out.status.success() {
        return String::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str::<Value>(text.trim())
        .ok()
        .and_then(|v| v.get("name").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
}

pub(crate) fn live_outputs_now() -> Vec<LiveOutput> {
    if which("niri").is_none() {
        return Vec::new();
    }
    let Ok(out) = Command::new("niri")
        .args(["msg", "-j", "outputs"])
        .stdin(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let json = String::from_utf8_lossy(&out.stdout);
    let focused = focused_output_name();
    parse_live_outputs(&json, &focused)
}

/// Connected outputs from DRM, used on the first setup when Niri cannot be
/// asked. Reads `/sys/class/drm/card*-*\/status`.
pub(crate) fn connected_output_names_in(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return names;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        if !file_name.starts_with("card") {
            continue;
        }
        let Some((_, output)) = file_name.split_once('-') else {
            continue;
        };
        if output.is_empty() {
            continue;
        }
        let status = fs::read_to_string(entry.path().join("status")).unwrap_or_default();
        if status.trim() != "connected" {
            continue;
        }
        if !names.iter().any(|n: &String| n.eq_ignore_ascii_case(output)) {
            names.push(output.to_string());
        }
    }
    names.sort();
    names
}

pub(crate) fn fallback_connected_outputs() -> Vec<String> {
    connected_output_names_in(Path::new("/sys/class/drm"))
}

// ---------------------------------------------------------------------------
// KDL parsing and generation
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokKind {
    Sep,
    Brace,
    Str,
    Word,
}

#[derive(Clone, Debug)]
struct Tok {
    kind: TokKind,
    val: String,
    raw: String,
}

fn tokenize(text: &str) -> Vec<Tok> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    let mut tokens = Vec::new();
    while i < n {
        let c = chars[i];
        if c == ' ' || c == '\t' || c == '\r' {
            i += 1;
        } else if c == '\n' || c == ';' {
            tokens.push(Tok {
                kind: TokKind::Sep,
                val: c.to_string(),
                raw: c.to_string(),
            });
            i += 1;
        } else if c == '/' && i + 1 < n && chars[i + 1] == '/' {
            let mut j = i + 2;
            while j < n && chars[j] != '\n' {
                j += 1;
            }
            i = j;
        } else if c == '/' && i + 1 < n && chars[i + 1] == '*' {
            let mut j = i + 2;
            while j + 1 < n && !(chars[j] == '*' && chars[j + 1] == '/') {
                j += 1;
            }
            i = if j + 1 < n { j + 2 } else { n };
        } else if c == '{' || c == '}' {
            tokens.push(Tok {
                kind: TokKind::Brace,
                val: c.to_string(),
                raw: c.to_string(),
            });
            i += 1;
        } else if c == '"' {
            let start = i;
            let mut j = i + 1;
            let mut buf = String::new();
            while j < n {
                let ch = chars[j];
                if ch == '\\' && j + 1 < n {
                    let next = chars[j + 1];
                    match next {
                        'n' => buf.push('\n'),
                        't' => buf.push('\t'),
                        other => buf.push(other),
                    }
                    j += 2;
                } else if ch == '"' {
                    j += 1;
                    break;
                } else {
                    buf.push(ch);
                    j += 1;
                }
            }
            let raw: String = chars[start..j].iter().collect();
            tokens.push(Tok {
                kind: TokKind::Str,
                val: buf,
                raw,
            });
            i = j;
        } else {
            let start = i;
            let mut j = i;
            while j < n
                && !matches!(chars[j], ' ' | '\t' | '\r' | '\n' | ';' | '{' | '}' | '"')
            {
                j += 1;
            }
            let word: String = chars[start..j].iter().collect();
            tokens.push(Tok {
                kind: TokKind::Word,
                val: word.clone(),
                raw: word,
            });
            i = j;
        }
    }
    tokens
}

#[derive(Clone, Debug)]
struct Node {
    name: String,
    args: Vec<Tok>,
    props: Vec<(String, String)>,
    children: Vec<Node>,
}

fn parse_nodes(tokens: &[Tok]) -> Vec<Node> {
    fn block(tokens: &[Tok], mut i: usize) -> (Vec<Node>, usize) {
        let mut nodes = Vec::new();
        while i < tokens.len() {
            let tok = &tokens[i];
            match tok.kind {
                TokKind::Sep => {
                    i += 1;
                    continue;
                }
                TokKind::Brace if tok.val == "}" => return (nodes, i + 1),
                TokKind::Brace => {
                    i += 1;
                    continue;
                }
                _ => {}
            }
            let mut node = Node {
                name: tok.val.clone(),
                args: Vec::new(),
                props: Vec::new(),
                children: Vec::new(),
            };
            i += 1;
            while i < tokens.len() {
                let next = &tokens[i];
                if next.kind == TokKind::Sep {
                    i += 1;
                    break;
                }
                if next.kind == TokKind::Brace && next.val == "{" {
                    let (children, after) = block(tokens, i + 1);
                    node.children = children;
                    i = after;
                    break;
                }
                if next.kind == TokKind::Brace && next.val == "}" {
                    break;
                }
                if next.kind == TokKind::Word
                    && next.val.contains('=')
                    && !next.val.starts_with('=')
                {
                    if let Some((key, val)) = next.val.split_once('=') {
                        node.props.push((key.to_string(), val.to_string()));
                    }
                } else {
                    node.args.push(next.clone());
                }
                i += 1;
            }
            nodes.push(node);
        }
        (nodes, i)
    }
    block(tokens, 0).0
}

fn arg_val(node: &Node, idx: usize) -> String {
    node.args.get(idx).map(|tok| tok.val.clone()).unwrap_or_default()
}

fn prop<'a>(node: &'a Node, key: &str) -> Option<&'a str> {
    node.props
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// Parse the greeter KDL and return the output blocks in file order.
pub(crate) fn parse_greeter_config(text: &str) -> Vec<Monitor> {
    let nodes = parse_nodes(&tokenize(text));
    let mut monitors: Vec<Monitor> = Vec::new();
    for node in nodes {
        if node.name != "output" || node.args.is_empty() || node.args[0].kind != TokKind::Str {
            continue;
        }
        let name = node.args[0]
            .val
            .replace('\n', " ")
            .replace('|', "/");
        let key_name = if let Some(existing) = monitors
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(&name))
        {
            let existing_name = existing.name.clone();
            if let Some(slot) = monitors
                .iter_mut()
                .find(|m| m.name.eq_ignore_ascii_case(&name))
            {
                *slot = Monitor::new(&existing_name);
            }
            existing_name
        } else {
            monitors.push(Monitor::new(&name));
            name.clone()
        };
        let Some(monitor) = monitors.iter_mut().find(|m| m.name == key_name) else {
            continue;
        };
        let mut enabled = true;
        for child in &node.children {
            match child.name.as_str() {
                "off" => enabled = false,
                "mode" => {
                    let mode = arg_val(child, 0).replace('\n', " ");
                    if !mode.is_empty() {
                        monitor.mode = mode;
                        monitor.mode_custom = prop(child, "custom") == Some("true");
                    }
                }
                "modeline" => {
                    let raw = child
                        .args
                        .iter()
                        .map(|tok| tok.raw.clone())
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !raw.is_empty() {
                        monitor.modeline = raw;
                    }
                }
                "scale" => {
                    let value = arg_val(child, 0);
                    if !value.is_empty() {
                        monitor.scale = value;
                    }
                }
                "transform" => {
                    let value = arg_val(child, 0);
                    if !value.is_empty() {
                        monitor.transform = value;
                    }
                }
                "position" => {
                    if let Some(x) = prop(child, "x") {
                        if !x.is_empty() {
                            monitor.pos_x = x.to_string();
                        }
                    }
                    if let Some(y) = prop(child, "y") {
                        if !y.is_empty() {
                            monitor.pos_y = y.to_string();
                        }
                    }
                }
                "focus-at-startup" => monitor.focus = true,
                "variable-refresh-rate" => {
                    monitor.vrr = if prop(child, "on-demand") == Some("true") {
                        Vrr::OnDemand
                    } else {
                        Vrr::Always
                    };
                }
                "backdrop-color" => {
                    let value = arg_val(child, 0);
                    if !value.is_empty() {
                        monitor.backdrop = value;
                    }
                }
                _ => {}
            }
        }
        monitor.enabled = enabled;
    }
    monitors
}

pub(crate) fn kdl_escape(input: &str) -> String {
    input.replace('\\', "\\\\").replace('"', "\\\"")
}

const HEADER: &str = "// Niri as the login screen's compositor (# Managed by `mandara greeter install`).\nhotkey-overlay { skip-at-startup; }\nprefer-no-csd\nanimations { off; }\nspawn-at-startup \"sh\" \"-c\" \"/usr/bin/mandara greeter; niri msg action quit --skip-confirmation\"\nwindow-rule { open-fullscreen true; }\n\n// Monitors for the login screen. Change them with:\n//     ujust configure-greeter-monitors\n// To see monitor names and modes in Niri, run:\n//     niri msg outputs\n";

/// Generate the greeter KDL exactly like configure-greeter-monitors.sh.
pub(crate) fn generate_config(monitors: &[Monitor]) -> String {
    let mut out = String::from(HEADER);
    if monitors.is_empty() {
        out.push_str("\n// No monitor blocks are set, so Niri uses its automatic layout.\n");
        return out;
    }
    for monitor in monitors {
        out.push_str(&format!("\noutput \"{}\" {{\n", kdl_escape(&monitor.name)));
        if !monitor.enabled {
            out.push_str("    off\n");
        } else {
            if !monitor.mode.is_empty() {
                if monitor.mode_custom {
                    out.push_str(&format!("    mode custom=true \"{}\"\n", monitor.mode));
                } else {
                    out.push_str(&format!("    mode \"{}\"\n", monitor.mode));
                }
            }
            if !monitor.modeline.is_empty() {
                out.push_str(&format!("    modeline {}\n", monitor.modeline));
            }
            if !monitor.scale.is_empty() {
                out.push_str(&format!("    scale {}\n", monitor.scale));
            }
            if !monitor.transform.is_empty() {
                out.push_str(&format!("    transform \"{}\"\n", monitor.transform));
            }
            if !monitor.pos_x.is_empty() && !monitor.pos_y.is_empty() {
                out.push_str(&format!(
                    "    position x={} y={}\n",
                    monitor.pos_x, monitor.pos_y
                ));
            }
            match monitor.vrr {
                Vrr::Off => {}
                Vrr::Always => out.push_str("    variable-refresh-rate\n"),
                Vrr::OnDemand => out.push_str("    variable-refresh-rate on-demand=true\n"),
            }
            if monitor.focus {
                out.push_str("    focus-at-startup\n");
            }
            if !monitor.backdrop.is_empty() {
                out.push_str(&format!("    backdrop-color \"{}\"\n", monitor.backdrop));
            }
        }
        out.push_str("}\n");
    }
    out
}

// ---------------------------------------------------------------------------
// Loading, first setup and validation
// ---------------------------------------------------------------------------

pub(crate) fn greeter_path() -> PathBuf {
    if let Ok(path) = std::env::var("ALYSS_GREETER_KDL") {
        if !path.trim().is_empty() {
            return PathBuf::from(path);
        }
    }
    PathBuf::from("/etc/skel/.config/niri/greeter.kdl")
}

#[derive(Clone, Debug)]
pub(crate) struct GreeterData {
    pub(crate) monitors: Vec<Monitor>,
    pub(crate) live: Vec<LiveOutput>,
    pub(crate) original_text: String,
    pub(crate) error: Option<String>,
}

/// Pick the starting monitors: the saved config, else the live Niri outputs,
/// else the connected DRM outputs.
pub(crate) fn initial_monitors(saved: Vec<Monitor>, live: &[LiveOutput], focused: &str) -> Vec<Monitor> {
    if !saved.is_empty() {
        return saved;
    }
    if !live.is_empty() {
        let mut out = Vec::new();
        let mut any_focus = false;
        for output in live {
            let is_focus = !focused.is_empty() && output.name == focused;
            if is_focus {
                any_focus = true;
            }
            out.push(Monitor::from_live(output, is_focus));
        }
        if !any_focus {
            if let Some(first) = out.first_mut() {
                first.focus = true;
            }
        }
        return out;
    }
    fallback_connected_outputs()
        .iter()
        .map(|name| Monitor::new(name))
        .collect()
}

pub(crate) fn load_greeter_data_from(
    path: &Path,
    live: Vec<LiveOutput>,
    focused: String,
) -> GreeterData {
    let mut error = None;
    let original_text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => {
            error = Some(format!("Could not read {}: {err}", path.display()));
            String::new()
        }
    };
    let saved = parse_greeter_config(&original_text);
    let monitors = initial_monitors(saved, &live, &focused);
    GreeterData {
        monitors,
        live,
        original_text,
        error,
    }
}

pub(crate) fn load_greeter_data() -> GreeterData {
    let path = greeter_path();
    let live = live_outputs_now();
    let focused = focused_output_name();
    load_greeter_data_from(&path, live, focused)
}

/// Ask `niri validate` to check a config file. When Niri is not installed the
/// check is skipped.
pub(crate) fn validate_config_file(path: &Path) -> Result<(), String> {
    if which("niri").is_none() {
        return Ok(());
    }
    let out = Command::new("niri")
        .args(["validate", "-c"])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("Could not run niri validate: {err}"))?;
    if out.status.success() {
        return Ok(());
    }
    let mut message = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if message.is_empty() {
        message = String::from_utf8_lossy(&out.stdout).trim().to_string();
    }
    if message.is_empty() {
        message = format!("niri validate exited with {}", out.status);
    }
    Err(message)
}

// ---------------------------------------------------------------------------
// Input validation helpers
// ---------------------------------------------------------------------------

/// Normalize a mode like the script: `2560x1440` -> `2560x1440`,
/// `2560x1440@60` -> `2560x1440@60.000`.
pub(crate) fn normalize_mode(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let (base, rate) = match raw.split_once('@') {
        Some((base, rate)) => (base, Some(rate)),
        None => (raw, None),
    };
    let (w_text, h_text) = base.split_once('x')?;
    if w_text.is_empty()
        || h_text.is_empty()
        || !w_text.chars().all(|c| c.is_ascii_digit())
        || !h_text.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let w: u64 = w_text.parse().ok()?;
    let h: u64 = h_text.parse().ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    match rate {
        None => Some(format!("{w}x{h}")),
        Some(rate) => {
            let (whole, frac) = match rate.split_once('.') {
                Some((whole, frac)) => (whole, Some(frac)),
                None => (rate, None),
            };
            if whole.is_empty() || !whole.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let frac = frac.unwrap_or("");
            if frac.len() > 3 || !frac.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            if rate.contains('.') && frac.is_empty() {
                return None;
            }
            let value: f64 = format!("{whole}.{}", if frac.is_empty() { "0" } else { frac })
                .parse()
                .ok()?;
            if value <= 0.0 {
                return None;
            }
            let frac_padded = format!("{frac:0<3}");
            Some(format!("{w}x{h}@{whole}.{frac_padded}"))
        }
    }
}

/// Validate a custom scale (greater than 0, at most 10).
pub(crate) fn validate_scale(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    let valid_chars = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.')
        && value.matches('.').count() <= 1
        && value.chars().any(|c| c.is_ascii_digit());
    let parsed: Option<f64> = value.parse().ok();
    match parsed {
        Some(scale) if valid_chars && scale > 0.0 && scale <= 10.0 => Ok(value.to_string()),
        _ => Err("Scale must be a number greater than 0 and at most 10.".into()),
    }
}

pub(crate) fn validate_position_coord(raw: &str, axis: &str) -> Result<String, String> {
    let value = raw.trim();
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        let example = if axis == "X" { "0 or 2560" } else { "0 or 20" };
        return Err(format!(
            "Type a whole number for {axis}, for example {example}."
        ));
    }
    Ok(value.to_string())
}

pub(crate) fn validate_backdrop(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    let bytes = value.as_bytes();
    if bytes.len() == 7
        && bytes[0] == b'#'
        && bytes[1..].iter().all(|c| c.is_ascii_hexdigit())
    {
        Ok(value.to_string())
    } else {
        Err("Use a color with a # and six hex digits, for example #001100.".into())
    }
}

pub(crate) const TRANSFORMS: [(&str, &str); 8] = [
    ("normal", "Normal"),
    ("90", "90 degrees counterclockwise"),
    ("180", "180 degrees"),
    ("270", "270 degrees counterclockwise"),
    ("flipped", "Flipped"),
    ("flipped-90", "Flipped, 90 degrees"),
    ("flipped-180", "Flipped, 180 degrees"),
    ("flipped-270", "Flipped, 270 degrees"),
];

pub(crate) const SCALE_PRESETS: [&str; 5] = ["1", "1.25", "1.5", "1.75", "2"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_empty_greeter_config() {
        let text = generate_config(&[]);
        assert!(text.starts_with("// Niri as the login screen's compositor"));
        assert!(text.contains("spawn-at-startup \"sh\" \"-c\" \"/usr/bin/mandara greeter; niri msg action quit --skip-confirmation\""));
        assert!(text.ends_with("\n// No monitor blocks are set, so Niri uses its automatic layout.\n"));
        assert!(!text.contains("output \""));
    }

    #[test]
    fn generates_monitor_blocks_like_the_script() {
        let monitor = Monitor {
            name: "DP-1".into(),
            enabled: true,
            mode: "2560x1440@144.000".into(),
            mode_custom: false,
            modeline: "173.00 1920 2048 2248 2576 1080 1083 1088 1120 \"-hsync\" \"+vsync\"".into(),
            scale: "1.5".into(),
            transform: "flipped-90".into(),
            pos_x: "0".into(),
            pos_y: "20".into(),
            focus: true,
            vrr: Vrr::OnDemand,
            backdrop: "#001100".into(),
        };
        let text = generate_config(&[monitor]);
        let expected = "\noutput \"DP-1\" {\n    mode \"2560x1440@144.000\"\n    modeline 173.00 1920 2048 2248 2576 1080 1083 1088 1120 \"-hsync\" \"+vsync\"\n    scale 1.5\n    transform \"flipped-90\"\n    position x=0 y=20\n    variable-refresh-rate on-demand=true\n    focus-at-startup\n    backdrop-color \"#001100\"\n}\n";
        assert!(text.ends_with(expected), "got:\n{text}");
    }

    #[test]
    fn generates_off_and_custom_mode() {
        let mut a = Monitor::new("HDMI-A-1");
        a.enabled = false;
        a.mode = "1920x1080".into();
        let mut b = Monitor::new("HDMI-A-2");
        b.mode = "2560x1440@100.000".into();
        b.mode_custom = true;
        b.vrr = Vrr::Always;
        let text = generate_config(&[a, b]);
        assert!(text.contains("\noutput \"HDMI-A-1\" {\n    off\n}\n"));
        assert!(text.contains(
            "\noutput \"HDMI-A-2\" {\n    mode custom=true \"2560x1440@100.000\"\n    variable-refresh-rate\n}\n"
        ));
    }

    #[test]
    fn parses_existing_greeter_config() {
        let text = r##"
// Comment with output "FAKE-1" { off }
/* block
   comment */
output "DP-1" {
    mode "2560x1440@144.000"
    scale 1.5
    transform "normal"
    position x=0 y=0
    focus-at-startup
    variable-refresh-rate on-demand=true
    backdrop-color "#001100"
}
output "HDMI-A-1" {
    mode custom=true "1920x1080@60.000"
    modeline 173.00 1920 2048 2248 2576 1080 1083 1088 1120 "-hsync" "+vsync"
    off
}
"##;
        let monitors = parse_greeter_config(text);
        assert_eq!(monitors.len(), 2);
        assert_eq!(monitors[0].name, "DP-1");
        assert!(monitors[0].enabled);
        assert_eq!(monitors[0].mode, "2560x1440@144.000");
        assert!(!monitors[0].mode_custom);
        assert_eq!(monitors[0].scale, "1.5");
        assert_eq!(monitors[0].transform, "normal");
        assert_eq!(monitors[0].pos_x, "0");
        assert_eq!(monitors[0].pos_y, "0");
        assert!(monitors[0].focus);
        assert_eq!(monitors[0].vrr, Vrr::OnDemand);
        assert_eq!(monitors[0].backdrop, "#001100");
        assert_eq!(monitors[1].name, "HDMI-A-1");
        assert!(!monitors[1].enabled);
        assert!(monitors[1].mode_custom);
        assert_eq!(
            monitors[1].modeline,
            "173.00 1920 2048 2248 2576 1080 1083 1088 1120 \"-hsync\" \"+vsync\""
        );
        // Like the script, an off monitor is written as just `off`, so its
        // other settings are dropped on the next load.
        let again = parse_greeter_config(&generate_config(&monitors));
        let mut off = Monitor::new("HDMI-A-1");
        off.enabled = false;
        assert_eq!(
            again,
            vec![
                Monitor {
                    modeline: String::new(),
                    ..monitors[0].clone()
                },
                off
            ]
        );
    }

    #[test]
    fn escapes_names_in_kdl() {
        let mut m = Monitor::new("weird\"name\\x");
        m.mode = "1920x1080".into();
        let text = generate_config(&[m]);
        assert!(text.contains("output \"weird\\\"name\\\\x\" {"));
    }

    #[test]
    fn parses_niri_json_outputs() {
        let json = r#"{
            "HDMI-A-1": {
                "make": "Dell Inc.",
                "model": "DELL U2720Q",
                "serial": "ABC",
                "modes": [
                    {"width": 3840, "height": 2160, "refresh_rate": 59940, "is_preferred": false},
                    {"width": 3840, "height": 2160, "refresh_rate": 60000, "is_preferred": true}
                ],
                "current_mode": 1,
                "is_custom_mode": false,
                "vrr_supported": true,
                "vrr_enabled": false,
                "logical": {"x": 0, "y": 0, "scale": 1.5, "transform": "Normal"}
            },
            "DP-1": {
                "make": "LG",
                "model": "27GL850",
                "modes": [
                    {"width": 2560, "height": 1440, "refresh_rate": 144000, "is_preferred": true}
                ],
                "current_mode": 0,
                "is_custom_mode": true,
                "vrr_supported": true,
                "vrr_enabled": true,
                "logical": {"x": 3840, "y": 0, "scale": 1, "transform": "Flipped-90"}
            }
        }"#;
        let live = parse_live_outputs(json, "DP-1");
        assert_eq!(live.len(), 2);
        assert_eq!(live[0].name, "DP-1");
        assert_eq!(live[0].current_mode, "2560x1440@144.000");
        assert!(live[0].current_custom);
        assert!(live[0].vrr_enabled);
        assert_eq!(live[0].transform, "flipped-90");
        assert_eq!(live[0].scale, "1");
        assert_eq!(live[0].x, "3840");
        assert_eq!(live[0].meta(), "LG 27GL850");
        assert_eq!(live[1].name, "HDMI-A-1");
        assert_eq!(live[1].current_mode, "3840x2160@60.000");
        assert_eq!(live[1].scale, "1.5");
        assert_eq!(live[1].transform, "normal");
        assert_eq!(live[1].modes.len(), 2);
        assert!(live[1].modes[1].preferred);
        assert!(live[1].modes[1].current);
        assert!(!live[1].vrr_enabled);
        assert_eq!(
            live[0].current_desc(),
            "mode 2560x1440@144.000 · scale 1 · flipped-90 · position 3840,0"
        );
    }

    #[test]
    fn first_setup_seeds_from_live_outputs() {
        let json = r#"{
            "DP-1": {
                "modes": [{"width": 2560, "height": 1440, "refresh_rate": 144000, "is_preferred": true}],
                "current_mode": 0,
                "logical": {"x": 0, "y": 0, "scale": 1, "transform": "Normal"},
                "vrr_enabled": true
            },
            "HDMI-A-1": {
                "modes": [{"width": 1920, "height": 1080, "refresh_rate": 60000}],
                "current_mode": 0,
                "logical": {"x": 2560, "y": 0, "scale": 1, "transform": "Normal"}
            }
        }"#;
        let live = parse_live_outputs(json, "HDMI-A-1");
        let monitors = initial_monitors(Vec::new(), &live, "HDMI-A-1");
        assert_eq!(monitors.len(), 2);
        assert_eq!(monitors[0].name, "DP-1");
        assert_eq!(monitors[0].mode, "2560x1440@144.000");
        assert_eq!(monitors[0].scale, "1");
        assert_eq!(monitors[0].pos_x, "0");
        assert!(!monitors[0].focus);
        assert_eq!(monitors[0].vrr, Vrr::Always);
        assert!(monitors[1].focus);
        // With no focused output the first one gets the focus.
        let monitors = initial_monitors(Vec::new(), &live, "");
        assert!(monitors[0].focus);
        assert!(!monitors[1].focus);
        // A saved config wins over the live outputs.
        let saved = vec![Monitor::new("SAVED-1")];
        let monitors = initial_monitors(saved, &live, "HDMI-A-1");
        assert_eq!(monitors.len(), 1);
        assert_eq!(monitors[0].name, "SAVED-1");
    }

    #[test]
    fn normalizes_modes_like_the_script() {
        assert_eq!(normalize_mode("1920x1080").as_deref(), Some("1920x1080"));
        assert_eq!(
            normalize_mode("2560x1440@120").as_deref(),
            Some("2560x1440@120.000")
        );
        assert_eq!(
            normalize_mode("2560x1440@59.9").as_deref(),
            Some("2560x1440@59.900")
        );
        assert_eq!(
            normalize_mode("2560x1440@59.940").as_deref(),
            Some("2560x1440@59.940")
        );
        assert_eq!(
            normalize_mode("2560x1440@0.5").as_deref(),
            Some("2560x1440@0.500")
        );
        assert!(normalize_mode("0x1080").is_none());
        assert!(normalize_mode("1920x").is_none());
        assert!(normalize_mode("1920x1080@").is_none());
        assert!(normalize_mode("1920x1080@60.").is_none());
        assert!(normalize_mode("1920x1080@60.1234").is_none());
        assert!(normalize_mode("1920X1080").is_none());
        assert!(normalize_mode("abc").is_none());
    }

    #[test]
    fn validates_scale_position_and_backdrop() {
        assert_eq!(validate_scale("1.5").unwrap(), "1.5");
        assert!(validate_scale("0").is_err());
        assert!(validate_scale("10").is_ok());
        assert!(validate_scale("10.1").is_err());
        assert!(validate_scale("abc").is_err());
        assert!(validate_scale("").is_err());
        assert_eq!(validate_position_coord("0", "X").unwrap(), "0");
        assert_eq!(validate_position_coord("-2560", "Y").unwrap(), "-2560");
        assert!(validate_position_coord("1.5", "X").is_err());
        assert!(validate_position_coord("", "Y").is_err());
        assert_eq!(validate_backdrop("#001100").unwrap(), "#001100");
        assert_eq!(validate_backdrop("#ABCDEF").unwrap(), "#ABCDEF");
        assert!(validate_backdrop("001100").is_err());
        assert!(validate_backdrop("#00110").is_err());
        assert!(validate_backdrop("#0011000").is_err());
    }

    #[test]
    fn reads_connected_drm_outputs() {
        let base = std::env::temp_dir().join(format!("alyss-utils-drm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("card0-DP-1")).unwrap();
        fs::create_dir_all(base.join("card0-HDMI-A-1")).unwrap();
        fs::create_dir_all(base.join("card0-eDP-1")).unwrap();
        fs::write(base.join("card0-DP-1/status"), "connected\n").unwrap();
        fs::write(base.join("card0-HDMI-A-1/status"), "disconnected\n").unwrap();
        fs::write(base.join("card0-eDP-1/status"), "connected\n").unwrap();
        let names = connected_output_names_in(&base);
        assert_eq!(names, vec!["DP-1".to_string(), "eDP-1".to_string()]);
        let _ = fs::remove_dir_all(&base);
    }
}
