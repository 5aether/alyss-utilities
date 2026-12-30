use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::theme::t;

/// Find an executable in PATH.
pub(crate) fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(program);
        if let Ok(meta) = fs::metadata(&candidate) {
            use std::os::unix::fs::PermissionsExt;
            if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
                return Some(candidate);
            }
        }
    }
    None
}

/// The accent color as "r;g;b", passed to scripts that run with pkexec.
pub(crate) fn accent_rgb() -> String {
    let accent = t().accent;
    format!(
        "{};{};{}",
        (accent >> 24) & 0xff,
        (accent >> 16) & 0xff,
        (accent >> 8) & 0xff
    )
}

// ---------------------------------------------------------------------------
// Hostname
// ---------------------------------------------------------------------------

/// The same rules as set-hostname.sh: letters, digits and hyphens, up to 64
/// characters, and it must start and end with a letter or a digit.
pub(crate) fn validate_hostname(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Type a hostname, for example alyss-pc.".into());
    }
    if name.len() > 64 {
        return Err("Use at most 64 characters.".into());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("Use only letters, digits and hyphens.".into());
    }
    let first_ok = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric());
    let last_ok = name
        .chars()
        .last()
        .is_some_and(|c| c.is_ascii_alphanumeric());
    if !first_ok || !last_ok {
        return Err("Do not start or end the hostname with a hyphen.".into());
    }
    Ok(name.to_string())
}

pub(crate) fn current_hostname() -> String {
    if let Ok(text) = fs::read_to_string("/proc/sys/kernel/hostname") {
        let name = text.trim();
        if !name.is_empty() {
            return name.to_string();
        }
    }
    std::env::var("HOSTNAME").unwrap_or_else(|_| "alyss".into())
}

// ---------------------------------------------------------------------------
// USB handbrake
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UsbDevice {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) bus: String,
    pub(crate) device: String,
}

pub(crate) fn is_device_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 9
        && bytes[4] == b':'
        && bytes[..4].iter().all(|c| c.is_ascii_hexdigit())
        && bytes[5..].iter().all(|c| c.is_ascii_hexdigit())
}

/// Parse `lsusb` output like:
/// `Bus 001 Device 002: ID 1021:1888 ACTIONS Semiconductor, Inc. ...`
pub(crate) fn parse_lsusb(output: &str) -> Vec<UsbDevice> {
    let mut devices = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((before, after)) = line.split_once("ID ") else {
            continue;
        };
        let after = after.trim();
        let mut parts = after.splitn(2, char::is_whitespace);
        let id = parts.next().unwrap_or("").to_lowercase();
        if !is_device_id(&id) {
            continue;
        }
        let label = parts
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        let words: Vec<&str> = before.split_whitespace().collect();
        let bus = words.get(1).copied().unwrap_or("").to_string();
        let device = words
            .get(3)
            .copied()
            .unwrap_or("")
            .trim_end_matches(':')
            .to_string();
        devices.push(UsbDevice {
            id,
            label: if label.is_empty() {
                "USB device".into()
            } else {
                label
            },
            bus,
            device,
        });
    }
    devices
}

pub(crate) fn list_usb_devices() -> Vec<UsbDevice> {
    match Command::new("lsusb").output() {
        Ok(out) if out.status.success() => {
            parse_lsusb(&String::from_utf8_lossy(&out.stdout))
        }
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Apple keyboard fnmode
// ---------------------------------------------------------------------------

pub(crate) struct FnModeStatus {
    pub(crate) on_cmdline: bool,
    pub(crate) running: Option<String>,
    pub(crate) other_cmdline_value: Option<String>,
}

pub(crate) fn fnmode_status() -> FnModeStatus {
    let mut on_cmdline = false;
    let mut other_cmdline_value = None;
    if let Ok(cmdline) = fs::read_to_string("/proc/cmdline") {
        for arg in cmdline.split_whitespace() {
            if let Some(value) = arg.strip_prefix("hid_apple.fnmode=") {
                if value == "2" {
                    on_cmdline = true;
                } else {
                    other_cmdline_value = Some(value.to_string());
                }
            }
        }
    }
    let running = fs::read_to_string("/sys/module/hid_apple/parameters/fnmode")
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    FnModeStatus {
        on_cmdline,
        running,
        other_cmdline_value,
    }
}

// ---------------------------------------------------------------------------
// Secure Boot key
// ---------------------------------------------------------------------------

pub(crate) const SECURE_BOOT_KEY: &str = "/etc/pki/akmods/certs/akmods-ublue.der";

pub(crate) fn secure_boot_cert_info() -> Option<String> {
    if !Path::new(SECURE_BOOT_KEY).is_file() {
        return None;
    }
    let out = Command::new("openssl")
        .args([
            "x509",
            "-inform",
            "DER",
            "-in",
            SECURE_BOOT_KEY,
            "-noout",
            "-subject",
            "-fingerprint",
            "-sha256",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

// ---------------------------------------------------------------------------
// Anti-cheat check report
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CheckStatus {
    Pass,
    Fail,
    Warn,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CheckItem {
    pub(crate) status: CheckStatus,
    pub(crate) title: String,
    pub(crate) details: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CheckReport {
    pub(crate) items: Vec<CheckItem>,
    pub(crate) summary: String,
    pub(crate) summary_ok: Option<bool>,
    pub(crate) notes: Vec<String>,
    pub(crate) can_set_kargs: bool,
    pub(crate) error: Option<String>,
}

impl CheckReport {
    pub(crate) fn failed(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.status == CheckStatus::Fail)
            .count()
    }

    pub(crate) fn passed(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.status == CheckStatus::Pass)
            .count()
    }
}

/// Turn the text output of check-anticheat.sh into a structured report.
pub(crate) fn parse_check_output(logs: &[String]) -> CheckReport {
    let mut report = CheckReport::default();
    for raw in logs {
        let line = raw.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let first = trimmed.chars().next().unwrap_or(' ');
        let rest = trimmed[first.len_utf8()..].trim_start();

        match first {
            '✓' | '✗' | '!' => {
                if rest.contains("checks failed") || rest.contains("checks passed") {
                    report.summary = rest.to_string();
                    report.summary_ok = Some(first == '✓');
                    continue;
                }
                if first == '✗' && rest.starts_with("Error:") {
                    report.error = Some(rest.trim_start_matches("Error:").trim().to_string());
                    continue;
                }
                if indent >= 1 {
                    let status = match first {
                        '✓' => CheckStatus::Pass,
                        '✗' => CheckStatus::Fail,
                        _ => CheckStatus::Warn,
                    };
                    report.items.push(CheckItem {
                        status,
                        title: rest.to_string(),
                        details: Vec::new(),
                    });
                } else {
                    report.notes.push(trimmed.to_string());
                }
            }
            _ => {
                if trimmed.starts_with('$') || trimmed.starts_with('✦') {
                    continue;
                }
                if indent >= 7 {
                    if let Some(last) = report.items.last_mut() {
                        last.details.push(trimmed.to_string());
                    } else {
                        report.notes.push(trimmed.to_string());
                    }
                    continue;
                }
                let text = trimmed.trim_start_matches('•').trim();
                if text.contains("check-anticheat --set-kargs") {
                    report.can_set_kargs = true;
                }
                if text.starts_with("To set the kernel arguments") {
                    report.can_set_kargs = true;
                    continue;
                }
                if !text.is_empty() {
                    report.notes.push(text.to_string());
                }
            }
        }
    }
    if report.summary_ok.is_none() && !report.items.is_empty() {
        report.summary_ok = Some(!report.items.iter().any(|i| i.status == CheckStatus::Fail));
    }
    if report.items.is_empty() && report.error.is_none() {
        if let Some(last) = logs
            .iter()
            .rev()
            .map(|line| line.trim())
            .find(|line| !line.is_empty())
        {
            report.error = Some(last.to_string());
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostname_rules_match_the_script() {
        assert_eq!(validate_hostname("alyss-pc").unwrap(), "alyss-pc");
        assert_eq!(validate_hostname("  A1  ").unwrap(), "A1");
        assert!(validate_hostname("").is_err());
        assert!(validate_hostname("-bad").is_err());
        assert!(validate_hostname("bad-").is_err());
        assert!(validate_hostname("bad name").is_err());
        assert!(validate_hostname("bad_name").is_err());
        assert!(validate_hostname(&"a".repeat(65)).is_err());
        assert!(validate_hostname(&"a".repeat(64)).is_ok());
    }

    #[test]
    fn parses_lsusb_lines() {
        let out = "\
Bus 001 Device 001: ID 1d6b:0002 Linux Foundation 2.0 root hub
Bus 001 Device 004: ID 1021:1888 ACTIONS Semiconductor, Inc. Handbrake
";
        let devices = parse_lsusb(out);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[1].id, "1021:1888");
        assert_eq!(devices[1].label, "ACTIONS Semiconductor, Inc. Handbrake");
        assert_eq!(devices[1].bus, "001");
        assert_eq!(devices[1].device, "004");
        assert!(is_device_id("1021:1888"));
        assert!(!is_device_id("1021-1888"));
        assert!(!is_device_id("102:1888"));
    }

    #[test]
    fn parses_anticheat_report() {
        let logs: Vec<String> = [
            "✦ Alyss Anti-cheat check",
            "  • Requirements: https://www.easy.ac/support/articles#linux-setup",
            "",
            "  ✓ Secure Boot enabled",
            "  ✗ Secure Boot enabled",
            "       Enable Secure Boot in your BIOS (mokutil says: SecureBoot disabled)",
            "       Before you enable it, run 'ujust enroll-secure-boot-key'",
            "  ✓ Only well-known Machine Owner Keys",
            "  ! Some warning",
            "       warning detail",
            "",
            "✗ 2 of 13 checks failed. Fix the items above, then reboot and run 'ujust check-anticheat' again.",
            "  • Kernel argument changes take effect after a reboot.",
            "",
            "To set the kernel arguments EAC needs, run ujust check-anticheat --set-kargs",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let report = parse_check_output(&logs);
        assert_eq!(report.items.len(), 4);
        assert_eq!(report.items[0].status, CheckStatus::Pass);
        assert_eq!(report.items[1].status, CheckStatus::Fail);
        assert_eq!(report.items[1].title, "Secure Boot enabled");
        assert_eq!(report.items[1].details.len(), 2);
        assert_eq!(report.items[2].status, CheckStatus::Pass);
        assert_eq!(report.items[3].status, CheckStatus::Warn);
        assert_eq!(report.items[3].details, vec!["warning detail".to_string()]);
        assert_eq!(report.failed(), 1);
        assert_eq!(report.passed(), 2);
        assert_eq!(report.summary_ok, Some(false));
        assert!(report.summary.contains("2 of 13"));
        assert!(report.can_set_kargs);
        assert!(report.notes.iter().any(|n| n.contains("Requirements")));
    }

    #[test]
    fn parses_anticheat_error() {
        let logs = vec!["✗ Error: Can't set EAC's kernel arguments. Secure Boot is off.".to_string()];
        let report = parse_check_output(&logs);
        assert!(report.items.is_empty());
        assert_eq!(
            report.error.as_deref(),
            Some("Can't set EAC's kernel arguments. Secure Boot is off.")
        );
    }
}
