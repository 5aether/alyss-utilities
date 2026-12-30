use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    Context, Div, FontWeight, IntoElement, Render, ScrollHandle, Stateful, Window, div, img,
    linear_color_stop, linear_gradient, px, relative, rgb, rgba,
};

use crate::assets::{AppImage, rendered_image};
use crate::discord_rpc::{self, RpcClient};
use crate::monitors::{
    self, GreeterData, Monitor, SCALE_PRESETS, TRANSFORMS, Vrr, normalize_mode,
    validate_backdrop, validate_position_coord, validate_scale,
};
use crate::runner::{JobPlan, RunControl, RunEvent};
use crate::sysutil::{
    self, CheckReport, CheckStatus, FnModeStatus, UsbDevice, validate_hostname,
};
use crate::text_input::TextInput;
use crate::theme::{Theme, read_mandara_theme, refresh_theme, t};
use crate::ui::{ButtonKind, button, chip, overlay, text_field, toggle};

const CHECK_SCRIPT: &str = "/usr/libexec/eac/check-anticheat.sh";
const ALYSS_SCRIPTS: &str = "/usr/libexec/alyss";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Main,
    Progress,
    CheckReport,
    Monitors,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RunStatus {
    Idle,
    Running,
    Finished,
    Cancelled,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Category {
    Gaming,
    System,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Utility {
    CheckAntiCheat,
    ContentManager,
    NoHesi,
    ProtonGe,
    Handbrake,
    Deadband,
    SecureBootKey,
    FnMode,
    Hostname,
    GreeterMonitors,
    DiscordRpc,
}

impl Utility {
    const ALL: [Utility; 11] = [
        Utility::CheckAntiCheat,
        Utility::ContentManager,
        Utility::NoHesi,
        Utility::ProtonGe,
        Utility::Handbrake,
        Utility::Deadband,
        Utility::SecureBootKey,
        Utility::FnMode,
        Utility::Hostname,
        Utility::GreeterMonitors,
        Utility::DiscordRpc,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn key(self) -> &'static str {
        match self {
            Utility::CheckAntiCheat => "check-anticheat",
            Utility::ContentManager => "content-manager",
            Utility::NoHesi => "no-hesi",
            Utility::ProtonGe => "proton-ge",
            Utility::Handbrake => "handbrake",
            Utility::Deadband => "deadband",
            Utility::SecureBootKey => "secure-boot-key",
            Utility::FnMode => "fnmode",
            Utility::Hostname => "hostname",
            Utility::GreeterMonitors => "greeter-monitors",
            Utility::DiscordRpc => "discord-rpc",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Utility::CheckAntiCheat => "Fortnite anti-cheat check",
            Utility::ContentManager => "Content Manager for Assetto Corsa",
            Utility::NoHesi => "No Hesi for Assetto Corsa",
            Utility::ProtonGe => "GE-Proton for Steam",
            Utility::Handbrake => "USB handbrake",
            Utility::Deadband => "Deadband for controllers and mice",
            Utility::SecureBootKey => "Secure Boot key",
            Utility::FnMode => "Apple keyboard function keys",
            Utility::Hostname => "Computer hostname",
            Utility::GreeterMonitors => "Login screen monitors",
            Utility::DiscordRpc => "Discord RPC for Flatpak apps",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Utility::CheckAntiCheat => {
                "Check everything Easy Anti-Cheat Linux v2 needs for Fortnite: Secure Boot, Machine Owner Keys, kernel options, lockdown, kexec and the BPF LSM. From the report you can set the missing kernel options or remove EAC's kernel options."
            }
            Utility::ContentManager => {
                "Install Content Manager, Custom Shaders Patch 0.3.1 and .NET Framework 4.8 for Assetto Corsa. It works alone or together with No Hesi. Steam and Assetto Corsa must be installed."
            }
            Utility::NoHesi => {
                "Install No Hesi Launcher, WebView2 and the fixes for Assetto Corsa. It works alone or together with Content Manager. Steam and Assetto Corsa must be installed."
            }
            Utility::ProtonGe => {
                "Install the latest GE-Proton release from GitHub into Steam. The wintrust fix that No Hesi needs is applied automatically."
            }
            Utility::Handbrake => {
                "Set up a USB handbrake as a joystick named Handbrake. The joystick stays available from boot, even when the handbrake is not connected."
            }
            Utility::Deadband => {
                "Install Deadband for supported controllers and mice, and add its device access rules. Deadband is installed for your user and appears in the app menu."
            }
            Utility::SecureBootKey => {
                "Enroll Universal Blue's Secure Boot key so Alyss can boot with Secure Boot on. The enrollment password in MOK Manager is universalblue."
            }
            Utility::FnMode => {
                "Set the kernel argument hid_apple.fnmode=2 so the F1-F12 keys of an Apple keyboard work as function keys. It applies now and after a reboot."
            }
            Utility::Hostname => {
                "Change the hostname everywhere: the running system, /etc/hostname and /etc/hosts."
            }
            Utility::GreeterMonitors => {
                "Configure the monitors of the Mandara login screen. It reads the current Niri outputs and lets you toggle and change every monitor setting: mode, scale, rotation, position, focus at startup, variable refresh rate, backdrop color and modeline."
            }
            Utility::DiscordRpc => {
                "Link the Discord RPC socket of a Flatpak Discord client to every Flatpak app. The tool searches installed clients and live sockets, lets you choose Equibop, Vesktop, Discord, WebCord or another client, sets the Flatpak override and recreates the link at every login."
            }
        }
    }

    fn category(self) -> Category {
        match self {
            Utility::CheckAntiCheat
            | Utility::ContentManager
            | Utility::NoHesi
            | Utility::ProtonGe
            | Utility::Handbrake
            | Utility::Deadband => Category::Gaming,
            _ => Category::System,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum JobKind {
    Utility(Utility),
    Check,
    CheckAction(CheckAction),
    SaveMonitors,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CheckAction {
    Set,
    Unset,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ToastKind {
    Success,
    Info,
    Error,
}

struct Toast {
    text: String,
    kind: ToastKind,
}

#[derive(Clone, Debug, PartialEq)]
enum PromptKind {
    YesNo,
    Continue,
}

#[derive(Clone, Debug)]
struct JobPrompt {
    question: String,
    kind: PromptKind,
}

struct MonitorEditor {
    monitors: Vec<Monitor>,
    original_text: String,
    selected: Option<usize>,
    preview: bool,
    error: Option<String>,
    status: Option<(String, bool)>,
    remove_confirm: Option<String>,
    add_error: Option<String>,
    mode_custom_toggle: bool,
    sidebar_scroll: ScrollHandle,
    add_name: gpui::Entity<TextInput>,
    mode_input: gpui::Entity<TextInput>,
    scale_input: gpui::Entity<TextInput>,
    pos_x_input: gpui::Entity<TextInput>,
    pos_y_input: gpui::Entity<TextInput>,
    backdrop_input: gpui::Entity<TextInput>,
    modeline_input: gpui::Entity<TextInput>,
}

impl MonitorEditor {
    fn new(monitors: Vec<Monitor>, original_text: String, cx: &mut Context<AppView>) -> Self {
        Self {
            monitors,
            original_text,
            selected: None,
            preview: false,
            error: None,
            status: None,
            remove_confirm: None,
            add_error: None,
            mode_custom_toggle: false,
            sidebar_scroll: ScrollHandle::new(),
            add_name: cx.new(|cx| TextInput::new("Name, like DP-1", cx)),
            mode_input: cx.new(|cx| TextInput::new("2560x1440@100.000", cx)),
            scale_input: cx.new(|cx| TextInput::new("1.5", cx)),
            pos_x_input: cx.new(|cx| TextInput::new("0", cx)),
            pos_y_input: cx.new(|cx| TextInput::new("0", cx)),
            backdrop_input: cx.new(|cx| TextInput::new("#001100", cx)),
            modeline_input: cx.new(|cx| {
                TextInput::new("173.00 1920 2048 2248 2576 1080 1083 1088 1120 \"-hsync\" \"+vsync\"", cx)
            }),
        }
    }
}

struct PendingMonitorsSave {
    content: String,
    snapshot: Vec<Monitor>,
    temp: PathBuf,
    #[allow(dead_code)]
    path: PathBuf,
}

pub(crate) struct AppView {
    screen: Screen,
    open_utility: Option<Utility>,
    toast: Option<Toast>,

    // Hostname section
    hostname_input: gpui::Entity<TextInput>,
    hostname_current: String,
    hostname_error: Option<String>,

    // Discord RPC section
    rpc_clients: Vec<RpcClient>,
    rpc_loaded: bool,
    rpc_selected: Option<String>,
    rpc_current: Option<String>,
    rpc_custom_input: gpui::Entity<TextInput>,
    rpc_error: Option<String>,

    // Handbrake section
    handbrake_input: gpui::Entity<TextInput>,
    handbrake_error: Option<String>,
    handbrake_selected: Option<String>,
    usb_devices: Vec<UsbDevice>,
    usb_loaded: bool,

    // System status
    fnmode: Option<FnModeStatus>,
    secure_boot_info: Option<String>,

    // Anti-cheat report
    check_report: Option<CheckReport>,
    check_confirm: Option<CheckAction>,
    check_scroll: ScrollHandle,

    // Greeter monitors
    greeter: GreeterData,
    greeter_loading: bool,
    editor: Option<MonitorEditor>,
    editor_scroll: ScrollHandle,
    preview_scroll: ScrollHandle,
    pending_save: Option<PendingMonitorsSave>,

    // Job progress popup
    ctrl: Arc<RunControl>,
    job_status: RunStatus,
    job_kind: Option<JobKind>,
    job_title: String,
    job_subtitle: String,
    job_success_message: String,
    job_smart_prompts: bool,
    job_user_stopped: bool,
    job_logs: Vec<String>,
    job_prompt: Option<JobPrompt>,
    job_show_details: bool,
    job_exit_error: Option<String>,
    job_code: Option<i32>,
    job_started: Instant,
    job_log_scroll: ScrollHandle,
    job_body_scroll: ScrollHandle,

    main_scroll: ScrollHandle,
}

impl AppView {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            screen: Screen::Main,
            open_utility: None,
            toast: None,
            hostname_input: cx.new(|cx| TextInput::new("alyss-pc", cx)),
            hostname_current: String::new(),
            hostname_error: None,
            rpc_clients: Vec::new(),
            rpc_loaded: false,
            rpc_selected: None,
            rpc_current: None,
            rpc_custom_input: cx.new(|cx| TextInput::new("org.example.Client", cx)),
            rpc_error: None,
            handbrake_input: cx.new(|cx| TextInput::new("1021:1888", cx)),
            handbrake_error: None,
            handbrake_selected: None,
            usb_devices: Vec::new(),
            usb_loaded: false,
            fnmode: None,
            secure_boot_info: None,
            check_report: None,
            check_confirm: None,
            check_scroll: ScrollHandle::new(),
            greeter: GreeterData {
                monitors: Vec::new(),
                live: Vec::new(),
                original_text: String::new(),
                error: None,
            },
            greeter_loading: false,
            editor: None,
            editor_scroll: ScrollHandle::new(),
            preview_scroll: ScrollHandle::new(),
            pending_save: None,
            ctrl: Arc::new(RunControl::new()),
            job_status: RunStatus::Idle,
            job_kind: None,
            job_title: String::new(),
            job_subtitle: String::new(),
            job_success_message: String::new(),
            job_smart_prompts: false,
            job_user_stopped: false,
            job_logs: Vec::new(),
            job_prompt: None,
            job_show_details: false,
            job_exit_error: None,
            job_code: None,
            job_started: Instant::now(),
            job_log_scroll: ScrollHandle::new(),
            job_body_scroll: ScrollHandle::new(),
            main_scroll: ScrollHandle::new(),
        }
    }

    // -----------------------------------------------------------------------
    // Background loading
    // -----------------------------------------------------------------------

    pub(crate) fn load_details(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send((
                sysutil::fnmode_status(),
                sysutil::secure_boot_cert_info(),
                sysutil::current_hostname(),
            ));
        });
        cx.spawn(async move |this, cx| {
            let mut result = None;
            while result.is_none() {
                match rx.try_recv() {
                    Ok(value) => result = Some(value),
                    Err(TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(60))
                            .await;
                    }
                    Err(TryRecvError::Disconnected) => {
                        result = Some((
                            sysutil::fnmode_status(),
                            None,
                            sysutil::current_hostname(),
                        ));
                    }
                }
            }
            let (fnmode, cert, hostname) = result.unwrap();
            let _ = this.update(cx, |view, cx| {
                if view.fnmode.is_none() {
                    view.fnmode = Some(fnmode);
                }
                if view.secure_boot_info.is_none() {
                    view.secure_boot_info = cert;
                }
                if view.hostname_current.is_empty() {
                    view.hostname_current = hostname;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn load_greeter_data(&mut self, cx: &mut Context<Self>) {
        if self.greeter_loading {
            return;
        }
        self.greeter_loading = true;
        cx.notify();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(monitors::load_greeter_data());
        });
        cx.spawn(async move |this, cx| {
            let mut result: Option<GreeterData> = None;
            while result.is_none() {
                match rx.try_recv() {
                    Ok(data) => result = Some(data),
                    Err(TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(60))
                            .await;
                    }
                    Err(TryRecvError::Disconnected) => {
                        result = Some(GreeterData {
                            monitors: Vec::new(),
                            live: Vec::new(),
                            original_text: String::new(),
                            error: Some("Could not load the greeter monitors.".into()),
                        });
                    }
                }
            }
            let data = result.unwrap();
            let _ = this.update(cx, |view, cx| {
                view.greeter = data;
                view.greeter_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Follow Mandara's generated GTK colors and update the UI when they change.
    pub(crate) fn watch_theme(&mut self, cx: &mut Context<Self>) {
        refresh_theme();
        cx.spawn(async move |this, cx| {
            let mut current = t();
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(2))
                    .await;
                let next = read_mandara_theme().unwrap_or_else(Theme::default_palette);
                if next != current {
                    current = next;
                    crate::theme::set_theme(next);
                    let _ = this.update(cx, |_view, cx| cx.notify());
                }
            }
        })
        .detach();
    }

    // -----------------------------------------------------------------------
    // Inline utility popups
    // -----------------------------------------------------------------------

    fn toggle_utility(&mut self, utility: Utility, cx: &mut Context<Self>) {
        if self.open_utility == Some(utility) {
            self.open_utility = None;
        } else {
            self.open_utility = Some(utility);
            match utility {
                Utility::Handbrake => {
                    self.usb_devices = sysutil::list_usb_devices();
                    self.usb_loaded = true;
                    if let Some(selected) = &self.handbrake_selected {
                        if !self
                            .usb_devices
                            .iter()
                            .any(|device| device.id == *selected)
                        {
                            self.handbrake_selected = None;
                        }
                    }
                    self.handbrake_error = None;
                }
                Utility::Hostname => {
                    self.hostname_current = sysutil::current_hostname();
                    self.hostname_input.update(cx, |input, cx| input.set_text("", cx));
                    self.hostname_error = None;
                }
                Utility::FnMode => {
                    self.fnmode = Some(sysutil::fnmode_status());
                }
                Utility::SecureBootKey => {
                    if self.secure_boot_info.is_none() {
                        self.secure_boot_info = sysutil::secure_boot_cert_info();
                    }
                }
                Utility::DiscordRpc => {
                    self.reload_rpc();
                }
                _ => {}
            }
        }
        cx.notify();
    }

    fn refresh_usb(&mut self, cx: &mut Context<Self>) {
        self.usb_devices = sysutil::list_usb_devices();
        self.usb_loaded = true;
        self.handbrake_error = None;
        cx.notify();
    }

    fn select_usb(&mut self, id: String, cx: &mut Context<Self>) {
        self.handbrake_selected = Some(id);
        self.handbrake_error = None;
        self.handbrake_input.update(cx, |input, cx| input.set_text("", cx));
        cx.notify();
    }

    fn apply_hostname(&mut self, cx: &mut Context<Self>) {
        let raw = self.hostname_input.read(cx).text().to_string();
        match validate_hostname(&raw) {
            Err(err) => {
                self.hostname_error = Some(err);
                cx.notify();
            }
            Ok(name) => {
                if name == self.hostname_current {
                    self.hostname_error = Some("This is already the hostname.".into());
                    cx.notify();
                    return;
                }
                self.hostname_error = None;
                let mut plan = JobPlan::new(
                    "Change hostname",
                    &format!("Setting the hostname to {name}"),
                    &format!(
                        "The hostname is now {name}. Open a new terminal to see the new name in the shell prompt."
                    ),
                    vec![
                        format!("{ALYSS_SCRIPTS}/set-hostname.sh"),
                        name.clone(),
                    ],
                );
                plan.root = true;
                plan.initial_input = Some("y\n".into());
                self.start_job(plan, JobKind::Utility(Utility::Hostname), cx);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Discord RPC
    // -----------------------------------------------------------------------

    fn reload_rpc(&mut self) {
        self.rpc_clients = discord_rpc::detect(None);
        self.rpc_current = discord_rpc::current_client();
        self.rpc_loaded = true;
        let still_listed = self
            .rpc_selected
            .as_deref()
            .is_some_and(|id| self.rpc_clients.iter().any(|c| c.app_id == id));
        if !still_listed {
            self.rpc_selected = self
                .rpc_clients
                .iter()
                .find(|c| c.installed && c.live)
                .map(|c| c.app_id.clone())
                .or_else(|| {
                    self.rpc_clients
                        .iter()
                        .find(|c| c.live)
                        .map(|c| c.app_id.clone())
                })
                .or_else(|| {
                    self.rpc_current
                        .clone()
                        .filter(|id| self.rpc_clients.iter().any(|c| &c.app_id == id))
                })
                .or_else(|| {
                    self.rpc_clients
                        .iter()
                        .find(|c| c.installed)
                        .map(|c| c.app_id.clone())
                })
                .or_else(|| self.rpc_clients.first().map(|c| c.app_id.clone()));
        }
        self.rpc_error = None;
    }

    fn select_rpc(&mut self, app_id: String, cx: &mut Context<Self>) {
        self.rpc_selected = Some(app_id);
        self.rpc_error = None;
        cx.notify();
    }

    fn add_custom_rpc(&mut self, cx: &mut Context<Self>) {
        let raw = self.rpc_custom_input.read(cx).text().to_string();
        match discord_rpc::normalize_app_id(&raw) {
            Ok(app_id) => {
                self.rpc_clients = discord_rpc::detect(Some(&app_id));
                self.rpc_selected = Some(app_id);
                self.rpc_custom_input
                    .update(cx, |input, cx| input.set_text("", cx));
                self.rpc_error = None;
            }
            Err(err) => self.rpc_error = Some(err),
        }
        cx.notify();
    }

    fn apply_rpc(&mut self, cx: &mut Context<Self>) {
        let Some(app_id) = self.rpc_selected.clone() else {
            self.rpc_error = Some("Choose a Discord client first.".into());
            cx.notify();
            return;
        };
        let selected_live = self
            .rpc_clients
            .iter()
            .find(|c| c.app_id == app_id)
            .map(|c| c.live)
            .unwrap_or(false);
        match discord_rpc::apply(&app_id) {
            Ok(mut warnings) => {
                let name = self
                    .rpc_clients
                    .iter()
                    .find(|c| c.app_id == app_id)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| app_id.clone());
                if !selected_live {
                    warnings.push(format!(
                        "{name} is not running now, so apps cannot connect until you start it."
                    ));
                }
                self.reload_rpc();
                self.rpc_selected = Some(app_id);
                let mut text = format!(
                    "Discord RPC now uses {name}. Restart your Flatpak apps so they pick up the new access."
                );
                for warning in warnings {
                    text.push(' ');
                    text.push_str(&warning);
                }
                self.toast = Some(Toast {
                    text,
                    kind: ToastKind::Success,
                });
            }
            Err(err) => self.rpc_error = Some(err),
        }
        cx.notify();
    }

    fn apply_handbrake(&mut self, cx: &mut Context<Self>) {
        let manual = self
            .handbrake_input
            .read(cx)
            .text()
            .trim()
            .to_lowercase();
        let device = if !manual.is_empty() {
            manual
        } else if let Some(selected) = &self.handbrake_selected {
            selected.clone()
        } else {
            self.handbrake_error =
                Some("Choose a USB device from the list or type its ID.".into());
            cx.notify();
            return;
        };
        if !sysutil::is_device_id(&device) {
            self.handbrake_error =
                Some("The device ID must look like 1021:1888 (four hex digits, a colon, four hex digits).".into());
            cx.notify();
            return;
        }
        if !self.usb_devices.iter().any(|d| d.id == device) {
            self.handbrake_error = Some(format!(
                "{device} is not in the USB device list. Connect the handbrake and click Refresh."
            ));
            cx.notify();
            return;
        }
        self.handbrake_error = None;
        let mut plan = JobPlan::new(
            "USB handbrake setup",
            &format!("Setting up the Handbrake joystick on {device}"),
            "Handbrake setup finished. In Assetto Corsa, open Options > Controls > Handbrake and choose Handbrake axis X. Turn on Invert if the brake works backwards.",
            vec![format!("{ALYSS_SCRIPTS}/setup-handbrake.sh"), device],
        );
        plan.initial_input = Some("y\n".into());
        self.start_job(plan, JobKind::Utility(Utility::Handbrake), cx);
    }

    fn run_fnmode(&mut self, cx: &mut Context<Self>) {
        let mut plan = JobPlan::new(
            "Apple keyboard function keys",
            "Setting hid_apple.fnmode=2",
            "The F1-F12 keys now work as function keys. A reboot keeps hid_apple.fnmode=2 active.",
            vec![format!("{ALYSS_SCRIPTS}/set-fnmode.sh")],
        );
        plan.root = true;
        plan.initial_input = Some("y\n".into());
        self.start_job(plan, JobKind::Utility(Utility::FnMode), cx);
    }

    fn start_simple_script(&mut self, utility: Utility, cx: &mut Context<Self>) {
        let (title, subtitle, success, script, smart) = match utility {
            Utility::ContentManager => (
                "Content Manager setup",
                "Installing Content Manager, Custom Shaders Patch and .NET Framework",
                "Content Manager is ready. Start it from the app menu, the desktop shortcut or with ac-content-manager.",
                "setup-content-manager.sh",
                true,
            ),
            Utility::NoHesi => (
                "No Hesi setup",
                "Installing No Hesi Launcher, WebView2 and the Assetto Corsa fixes",
                "No Hesi Launcher is ready. Sign in with your No Hesi account. The launcher installs Custom Shaders Patch on first start.",
                "setup-no-hesi.sh",
                true,
            ),
            Utility::ProtonGe => (
                "GE-Proton installer",
                "Installing the latest GE-Proton release into Steam",
                "The latest GE-Proton is installed in Steam. Restart Steam and select it for Assetto Corsa in Properties > Compatibility.",
                "install-proton-ge.sh",
                false,
            ),
            Utility::Deadband => (
                "Deadband setup",
                "Installing Deadband and its device access rules",
                "Deadband is ready. Start it from the app menu or with deadband. Unplug and reconnect your controller or mouse once before you use it.",
                "setup-deadband.sh",
                false,
            ),
            _ => return,
        };
        let mut plan = JobPlan::new(
            title,
            subtitle,
            success,
            vec![format!("{ALYSS_SCRIPTS}/{script}")],
        );
        plan.smart_prompts = smart;
        self.start_job(plan, JobKind::Utility(utility), cx);
    }

    fn enroll_secure_boot_key(&mut self, cx: &mut Context<Self>) {
        let script = r#"set -euo pipefail
KEY=/etc/pki/akmods/certs/akmods-ublue.der
if [ ! -r "$KEY" ]; then
    echo "✗ Error: $KEY is missing. This command only works on Alyss." >&2
    exit 1
fi
echo "▸ Universal Blue Secure Boot key"
openssl x509 -inform DER -in "$KEY" -noout -subject -fingerprint -sha256 2>/dev/null | while IFS= read -r line; do echo "  • $line"; done
echo "▸ Enroll the key"
mokutil --timeout -1
printf '%s\n%s\n' universalblue universalblue | mokutil --import "$KEY"
echo "✓ Universal Blue's key is pending enrollment"
echo "▸ Next steps"
echo "  • Reboot the computer."
echo "  • In MOK Manager, choose Enroll MOK, Continue, Yes."
echo "  • Enter the password: universalblue"
echo "  • Enable Secure Boot in the firmware settings if it is off."
echo "  • After Alyss starts, run the Fortnite anti-cheat check."
"#;
        let mut plan = JobPlan::new(
            "Secure Boot key enrollment",
            "Enrolling Universal Blue's Secure Boot key",
            "Universal Blue's key is pending enrollment. Reboot, enroll it in MOK Manager with the password universalblue, then enable Secure Boot in the firmware settings.",
            vec!["/bin/bash".into(), "-c".into(), script.into()],
        );
        plan.root = true;
        self.start_job(plan, JobKind::Utility(Utility::SecureBootKey), cx);
    }

    // -----------------------------------------------------------------------
    // Anti-cheat check
    // -----------------------------------------------------------------------

    fn start_check(&mut self, cx: &mut Context<Self>) {
        let mut plan = JobPlan::new(
            "Anti-cheat check",
            "Checking Easy Anti-Cheat Linux v2 requirements",
            "",
            vec![CHECK_SCRIPT.to_string()],
        );
        plan.root = true;
        self.start_job(plan, JobKind::Check, cx);
    }

    fn run_check_action(&mut self, action: CheckAction, cx: &mut Context<Self>) {
        let (flag, title, subtitle, success) = match action {
            CheckAction::Set => (
                "--set-kargs",
                "Set EAC kernel options",
                "Adding EAC's kernel options for the next boot",
                "EAC's kernel options are set for the next boot. Reboot to apply them, then run the check again.",
            ),
            CheckAction::Unset => (
                "--unset-kargs",
                "Remove EAC kernel options",
                "Removing EAC's kernel options for the next boot",
                "EAC's kernel options are removed for the next boot. Reboot to apply it.",
            ),
        };
        let mut plan = JobPlan::new(
            title,
            subtitle,
            success,
            vec![CHECK_SCRIPT.to_string(), flag.to_string()],
        );
        plan.root = true;
        plan.initial_input = Some("y\n".into());
        self.check_confirm = None;
        self.start_job(plan, JobKind::CheckAction(action), cx);
    }

    fn close_check_report(&mut self, cx: &mut Context<Self>) {
        self.screen = Screen::Main;
        self.check_confirm = None;
        self.check_report = None;
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Job runner
    // -----------------------------------------------------------------------

    fn apply_log(&mut self, text: String, replace: bool) {
        if replace {
            if let Some(last) = self.job_logs.last_mut() {
                *last = text.clone();
            } else if !text.is_empty() {
                self.job_logs.push(text.clone());
            }
        } else if !text.trim().is_empty() {
            self.job_logs.push(text.clone());
            if self.job_logs.len() > 1500 {
                let extra = self.job_logs.len() - 1500;
                self.job_logs.drain(..extra);
            }
        }
        self.detect_prompt(&text);
    }

    fn detect_prompt(&mut self, text: &str) {
        if !self.job_smart_prompts
            || !matches!(self.job_status, RunStatus::Running)
            || self.job_prompt.is_some()
        {
            return;
        }
        let clean = text.trim();
        if clean.is_empty() {
            return;
        }
        if clean.contains("Press Enter when this is done") {
            self.job_prompt = Some(JobPrompt {
                question: "Follow the Steam steps in the details below. When the Assetto Corsa prefix is ready, click Continue. To stop the setup, click Stop.".into(),
                kind: PromptKind::Continue,
            });
            self.job_show_details = true;
            return;
        }
        let bracket = if clean.ends_with("[y/N]") {
            Some("[y/N]")
        } else if clean.ends_with("[Y/n]") {
            Some("[Y/n]")
        } else {
            None
        };
        if let Some(bracket) = bracket {
            if clean.contains('?') {
                let question = clean
                    .trim_end_matches(bracket)
                    .trim()
                    .trim_start_matches(|c: char| !c.is_alphanumeric())
                    .to_string();
                let question = if question.ends_with('?') {
                    question
                } else {
                    format!("{question}?")
                };
                self.job_prompt = Some(JobPrompt {
                    question,
                    kind: PromptKind::YesNo,
                });
            }
        }
    }

    fn answer_prompt(&mut self, yes: bool, cx: &mut Context<Self>) {
        let Some(prompt) = self.job_prompt.take() else {
            return;
        };
        let text = match prompt.kind {
            PromptKind::YesNo => {
                if yes {
                    "y\n"
                } else {
                    "n\n"
                }
            }
            PromptKind::Continue => {
                if yes {
                    "\n"
                } else {
                    self.job_user_stopped = true;
                    "q\n"
                }
            }
        };
        self.ctrl.send_input(text);
        cx.notify();
    }

    fn start_job(&mut self, plan: JobPlan, kind: JobKind, cx: &mut Context<Self>) {
        if matches!(self.job_status, RunStatus::Running) {
            return;
        }
        self.ctrl.reset();
        self.job_status = RunStatus::Running;
        self.job_kind = Some(kind);
        self.job_title = plan.title.clone();
        self.job_subtitle = plan.subtitle.clone();
        self.job_success_message = plan.success_message.clone();
        self.job_smart_prompts = plan.smart_prompts;
        self.job_user_stopped = false;
        self.job_logs.clear();
        self.job_prompt = None;
        self.job_show_details = false;
        self.job_exit_error = None;
        self.job_code = None;
        self.job_started = Instant::now();
        self.job_log_scroll = ScrollHandle::new();
        self.job_body_scroll = ScrollHandle::new();
        self.open_utility = None;
        self.toast = None;
        self.screen = Screen::Progress;
        cx.notify();

        let (tx, rx) = mpsc::channel();
        let ctrl = self.ctrl.clone();
        thread::spawn(move || crate::runner::run_job(plan, ctrl, tx));

        cx.spawn(async move |this, cx| {
            let mut done = false;
            while !done {
                loop {
                    match rx.try_recv() {
                        Ok(RunEvent::Line { text, replace }) => {
                            let _ = this.update(cx, |view, cx| {
                                view.apply_log(text, replace);
                                view.job_log_scroll.scroll_to_bottom();
                                cx.notify();
                            });
                        }
                        Ok(RunEvent::Exit {
                            code,
                            cancelled,
                            error,
                        }) => {
                            let _ = this.update(cx, |view, cx| {
                                view.handle_exit(code, cancelled, error, cx);
                                view.job_log_scroll.scroll_to_bottom();
                                cx.notify();
                            });
                            done = true;
                            break;
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            let _ = this.update(cx, |view, cx| {
                                view.handle_exit(
                                    None,
                                    true,
                                    Some("The command ended without a result.".into()),
                                    cx,
                                );
                                cx.notify();
                            });
                            done = true;
                            break;
                        }
                    }
                }
                if !done {
                    cx.background_executor()
                        .timer(Duration::from_millis(35))
                        .await;
                }
            }
        })
        .detach();

        // Repaint timer so the progress animation moves while the job runs.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let still_running = this
                    .update(cx, |view, cx| {
                        let running = matches!(view.job_status, RunStatus::Running);
                        if running {
                            cx.notify();
                        }
                        running
                    })
                    .unwrap_or(false);
                if !still_running {
                    break;
                }
            }
        })
        .detach();
    }

    fn handle_exit(
        &mut self,
        code: Option<i32>,
        cancelled: bool,
        mut error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let kind = self.job_kind.clone();
        let from_script = matches!(kind, Some(JobKind::Utility(_)));
        // Scripts exit 0 when the user answers no to a question, and exit 1
        // when the user clicks Stop at a "Press Enter" prompt.
        let stopped_in_script = self.job_user_stopped
            || (from_script
                && self
                    .job_logs
                    .iter()
                    .any(|line| line.contains("Nothing was changed.")));
        let cancelled = cancelled || stopped_in_script;
        if stopped_in_script {
            error = None;
        }
        self.job_exit_error = error;
        self.job_code = code;
        self.job_prompt = None;
        self.job_status = if cancelled {
            RunStatus::Cancelled
        } else {
            RunStatus::Finished
        };

        let success = !cancelled && self.job_exit_error.is_none() && code == Some(0);

        if matches!(kind, Some(JobKind::Check)) && !cancelled {
            let mut report = sysutil::parse_check_output(&self.job_logs);
            if let Some(err) = &self.job_exit_error {
                if report.error.is_none() {
                    report.error = Some(err.clone());
                }
            }
            if code != Some(0) && report.error.is_none() {
                report.error = Some(exit_message(code, &self.job_logs));
            }
            self.check_report = Some(report);
            self.check_confirm = None;
            self.job_kind = None;
            self.job_status = RunStatus::Idle;
            self.screen = Screen::CheckReport;
            self.check_scroll = ScrollHandle::new();
            cx.notify();
            return;
        }

        if !success && !cancelled {
            self.job_show_details = true;
            if self.job_exit_error.is_none() {
                self.job_exit_error = Some(exit_message(code, &self.job_logs));
            }
        }
    }

    fn cancel_job(&mut self, cx: &mut Context<Self>) {
        if matches!(self.job_status, RunStatus::Running) {
            self.ctrl.cancel.store(true, Ordering::SeqCst);
            cx.notify();
        }
    }

    fn finish_job(&mut self, cx: &mut Context<Self>) {
        if matches!(self.job_status, RunStatus::Running) {
            return;
        }
        let kind = self.job_kind.take();
        let success = matches!(self.job_status, RunStatus::Finished)
            && self.job_exit_error.is_none()
            && self.job_code == Some(0);
        let cancelled = matches!(self.job_status, RunStatus::Cancelled);
        match kind {
            Some(JobKind::Utility(utility)) => {
                self.job_status = RunStatus::Idle;
                self.screen = Screen::Main;
                if success {
                    self.toast = Some(Toast {
                        text: self.job_success_message.clone(),
                        kind: ToastKind::Success,
                    });
                    if utility == Utility::FnMode {
                        self.fnmode = Some(sysutil::fnmode_status());
                    }
                    if utility == Utility::Hostname {
                        self.hostname_current = sysutil::current_hostname();
                    }
                } else if cancelled {
                    self.toast = Some(Toast {
                        text: "Canceled. Nothing was changed.".into(),
                        kind: ToastKind::Info,
                    });
                } else {
                    self.toast = Some(Toast {
                        text: self.job_exit_error.clone().unwrap_or_else(|| {
                            "The command finished with errors. Open the details for more information."
                                .into()
                        }),
                        kind: ToastKind::Error,
                    });
                }
            }
            Some(JobKind::CheckAction(_)) => {
                self.job_status = RunStatus::Idle;
                if success {
                    self.start_check(cx);
                    return;
                }
                self.screen = Screen::CheckReport;
                if cancelled {
                    self.toast = Some(Toast {
                        text: "Canceled. Nothing was changed.".into(),
                        kind: ToastKind::Info,
                    });
                } else {
                    self.toast = Some(Toast {
                        text: self
                            .job_exit_error
                            .clone()
                            .unwrap_or_else(|| "The kernel options were not changed.".into()),
                        kind: ToastKind::Error,
                    });
                }
            }
            Some(JobKind::SaveMonitors) => {
                self.job_status = RunStatus::Idle;
                if success {
                    if let Some(pending) = self.pending_save.take() {
                        let _ = fs::remove_file(&pending.temp);
                        self.greeter.monitors = pending.snapshot.clone();
                        self.greeter.original_text = pending.content;
                        self.editor = None;
                        self.screen = Screen::Main;
                        self.toast = Some(Toast {
                            text: self.job_success_message.clone(),
                            kind: ToastKind::Success,
                        });
                    }
                } else {
                    if let Some(pending) = self.pending_save.take() {
                        let _ = fs::remove_file(&pending.temp);
                        let message = self.job_exit_error.clone().unwrap_or_else(|| {
                            "Could not save the greeter config. Nothing was changed.".into()
                        });
                        if let Some(editor) = self.editor.as_mut() {
                            editor.error = Some(message.clone());
                        }
                    }
                    self.screen = Screen::Monitors;
                    if cancelled {
                        self.toast = Some(Toast {
                            text: "Canceled. Nothing was changed.".into(),
                            kind: ToastKind::Info,
                        });
                    }
                }
            }
            Some(JobKind::Check) | None => {
                self.job_status = RunStatus::Idle;
                self.screen = Screen::Main;
            }
        }
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Monitor editor
    // -----------------------------------------------------------------------

    fn open_monitor_editor(&mut self, cx: &mut Context<Self>) {
        if self.greeter_loading {
            return;
        }
        let editor = MonitorEditor::new(
            self.greeter.monitors.clone(),
            self.greeter.original_text.clone(),
            cx,
        );
        self.editor = Some(editor);
        if let Some(editor) = self.editor.as_mut() {
            editor.selected = if editor.monitors.is_empty() {
                None
            } else {
                Some(0)
            };
        }
        self.sync_editor_inputs(cx);
        self.editor_scroll = ScrollHandle::new();
        self.preview_scroll = ScrollHandle::new();
        self.screen = Screen::Monitors;
        self.open_utility = None;
        cx.notify();
    }

    fn sync_editor_inputs(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let selected = editor
            .selected
            .and_then(|idx| editor.monitors.get(idx).cloned());
        editor.remove_confirm = None;
        editor.error = None;
        match selected {
            Some(monitor) => {
                editor.mode_custom_toggle = monitor.mode_custom;
                editor
                    .mode_input
                    .update(cx, |input, cx| input.set_text(monitor.mode.clone(), cx));
                editor
                    .scale_input
                    .update(cx, |input, cx| input.set_text(monitor.scale.clone(), cx));
                editor
                    .pos_x_input
                    .update(cx, |input, cx| input.set_text(monitor.pos_x.clone(), cx));
                editor
                    .pos_y_input
                    .update(cx, |input, cx| input.set_text(monitor.pos_y.clone(), cx));
                editor
                    .backdrop_input
                    .update(cx, |input, cx| input.set_text(monitor.backdrop.clone(), cx));
                editor
                    .modeline_input
                    .update(cx, |input, cx| input.set_text(monitor.modeline.clone(), cx));
            }
            None => {
                editor.mode_custom_toggle = false;
                for input in [
                    &editor.mode_input,
                    &editor.scale_input,
                    &editor.pos_x_input,
                    &editor.pos_y_input,
                    &editor.backdrop_input,
                    &editor.modeline_input,
                ] {
                    input.update(cx, |input, cx| input.set_text("", cx));
                }
            }
        }
    }

    fn editor_select(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            if index < editor.monitors.len() {
                editor.selected = Some(index);
                editor.add_error = None;
            }
        }
        self.sync_editor_inputs(cx);
        cx.notify();
    }

    fn editor_add_named(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.trim().to_string();
        if name.is_empty() {
            if let Some(editor) = self.editor.as_mut() {
                editor.add_error = Some("Type a monitor name, for example DP-1.".into());
            }
            cx.notify();
            return;
        }
        let live_match = self.greeter.live.iter().find(|output| {
            output.name.eq_ignore_ascii_case(&name)
        }).cloned();
        let canonical_name = live_match
            .as_ref()
            .map(|output| output.name.clone())
            .unwrap_or_else(|| name.clone());
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        if editor
            .monitors
            .iter()
            .any(|monitor| monitor.name.eq_ignore_ascii_case(&canonical_name))
        {
            editor.add_error = Some(format!("{canonical_name} is already in the config."));
            cx.notify();
            return;
        }
        let monitor = match &live_match {
            Some(output) => Monitor::from_live(output, false),
            None => Monitor::new(&canonical_name),
        };
        editor.monitors.push(monitor);
        editor.selected = Some(editor.monitors.len() - 1);
        editor.add_error = None;
        editor.add_name.update(cx, |input, cx| input.set_text("", cx));
        editor.status = None;
        self.sync_editor_inputs(cx);
        cx.notify();
    }

    fn editor_add_input(&mut self, cx: &mut Context<Self>) {
        let name = self
            .editor
            .as_ref()
            .map(|editor| editor.add_name.read(cx).text().to_string())
            .unwrap_or_default();
        self.editor_add_named(&name, cx);
    }

    fn editor_toggle_enabled(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            if let Some(monitor) = editor
                .selected
                .and_then(|idx| editor.monitors.get_mut(idx))
            {
                monitor.enabled = !monitor.enabled;
            }
            editor.status = None;
        }
        cx.notify();
    }

    fn editor_toggle_focus(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            if let Some(monitor) = editor
                .selected
                .and_then(|idx| editor.monitors.get_mut(idx))
            {
                monitor.focus = !monitor.focus;
            }
            editor.status = None;
        }
        cx.notify();
    }

    fn editor_set_mode(&mut self, mode: Option<String>, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            let Some(idx) = editor.selected else { return };
            let Some(monitor) = editor.monitors.get_mut(idx) else {
                return;
            };
            match mode {
                Some(value) => {
                    monitor.mode = value;
                    monitor.mode_custom = false;
                }
                None => {
                    monitor.mode.clear();
                    monitor.mode_custom = false;
                }
            }
            let text = monitor.mode.clone();
            editor.mode_custom_toggle = false;
            editor
                .mode_input
                .update(cx, |input, cx| input.set_text(text, cx));
            editor.error = None;
            editor.status = None;
        }
        cx.notify();
    }

    fn editor_toggle_mode_custom(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            editor.mode_custom_toggle = !editor.mode_custom_toggle;
        }
        cx.notify();
    }

    fn editor_apply_mode(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let raw = editor.mode_input.read(cx).text().to_string();
        let custom = editor.mode_custom_toggle;
        let Some(idx) = editor.selected else { return };
        let result = match normalize_mode(&raw) {
            Some(mode) if !custom || mode.contains('@') => Ok(mode),
            Some(_) => Err(
                "Use a custom mode like 2560x1440@100.000. The refresh rate is required."
                    .to_string(),
            ),
            None => Err(if custom {
                "Use a custom mode like 2560x1440@100.000. The refresh rate is required.".into()
            } else {
                "Use a mode like 2560x1440 or 2560x1440@144.000.".into()
            }),
        };
        let editor = self.editor.as_mut().unwrap();
        match result {
            Ok(mode) => {
                if let Some(monitor) = editor.monitors.get_mut(idx) {
                    monitor.mode = mode.clone();
                    monitor.mode_custom = custom;
                }
                editor
                    .mode_input
                    .update(cx, |input, cx| input.set_text(mode, cx));
                editor.error = None;
                editor.status = None;
            }
            Err(err) => editor.error = Some(err),
        }
        cx.notify();
    }

    fn editor_set_scale(&mut self, scale: Option<String>, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            let Some(idx) = editor.selected else { return };
            let Some(monitor) = editor.monitors.get_mut(idx) else {
                return;
            };
            monitor.scale = scale.unwrap_or_default();
            let text = monitor.scale.clone();
            editor
                .scale_input
                .update(cx, |input, cx| input.set_text(text, cx));
            editor.error = None;
            editor.status = None;
        }
        cx.notify();
    }

    fn editor_apply_scale(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let raw = editor.scale_input.read(cx).text().to_string();
        let Some(idx) = editor.selected else { return };
        let result = validate_scale(&raw);
        let editor = self.editor.as_mut().unwrap();
        match result {
            Ok(scale) => {
                if let Some(monitor) = editor.monitors.get_mut(idx) {
                    monitor.scale = scale.clone();
                }
                editor
                    .scale_input
                    .update(cx, |input, cx| input.set_text(scale, cx));
                editor.error = None;
                editor.status = None;
            }
            Err(err) => editor.error = Some(err),
        }
        cx.notify();
    }

    fn editor_set_transform(&mut self, transform: &'static str, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            if let Some(monitor) = editor
                .selected
                .and_then(|idx| editor.monitors.get_mut(idx))
            {
                monitor.transform = transform.to_string();
            }
            editor.error = None;
            editor.status = None;
        }
        cx.notify();
    }

    fn editor_set_position_auto(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            if let Some(monitor) = editor
                .selected
                .and_then(|idx| editor.monitors.get_mut(idx))
            {
                monitor.pos_x.clear();
                monitor.pos_y.clear();
            }
            editor
                .pos_x_input
                .update(cx, |input, cx| input.set_text("", cx));
            editor
                .pos_y_input
                .update(cx, |input, cx| input.set_text("", cx));
            editor.error = None;
            editor.status = None;
        }
        cx.notify();
    }

    fn editor_apply_position(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let raw_x = editor.pos_x_input.read(cx).text().to_string();
        let raw_y = editor.pos_y_input.read(cx).text().to_string();
        let Some(idx) = editor.selected else { return };
        let result = validate_position_coord(&raw_x, "X")
            .and_then(|x| validate_position_coord(&raw_y, "Y").map(|y| (x, y)));
        let editor = self.editor.as_mut().unwrap();
        match result {
            Ok((x, y)) => {
                if let Some(monitor) = editor.monitors.get_mut(idx) {
                    monitor.pos_x = x.clone();
                    monitor.pos_y = y.clone();
                }
                editor
                    .pos_x_input
                    .update(cx, |input, cx| input.set_text(x, cx));
                editor
                    .pos_y_input
                    .update(cx, |input, cx| input.set_text(y, cx));
                editor.error = None;
                editor.status = None;
            }
            Err(err) => editor.error = Some(err),
        }
        cx.notify();
    }

    fn editor_set_vrr(&mut self, vrr: Vrr, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            if let Some(monitor) = editor
                .selected
                .and_then(|idx| editor.monitors.get_mut(idx))
            {
                monitor.vrr = vrr;
            }
            editor.error = None;
            editor.status = None;
        }
        cx.notify();
    }

    fn editor_set_backdrop_auto(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            if let Some(monitor) = editor
                .selected
                .and_then(|idx| editor.monitors.get_mut(idx))
            {
                monitor.backdrop.clear();
            }
            editor
                .backdrop_input
                .update(cx, |input, cx| input.set_text("", cx));
            editor.error = None;
            editor.status = None;
        }
        cx.notify();
    }

    fn editor_apply_backdrop(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let raw = editor.backdrop_input.read(cx).text().to_string();
        let Some(idx) = editor.selected else { return };
        let result = validate_backdrop(&raw);
        let editor = self.editor.as_mut().unwrap();
        match result {
            Ok(color) => {
                if let Some(monitor) = editor.monitors.get_mut(idx) {
                    monitor.backdrop = color.clone();
                }
                editor
                    .backdrop_input
                    .update(cx, |input, cx| input.set_text(color, cx));
                editor.error = None;
                editor.status = None;
            }
            Err(err) => editor.error = Some(err),
        }
        cx.notify();
    }

    fn editor_set_modeline_none(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            if let Some(monitor) = editor
                .selected
                .and_then(|idx| editor.monitors.get_mut(idx))
            {
                monitor.modeline.clear();
            }
            editor
                .modeline_input
                .update(cx, |input, cx| input.set_text("", cx));
            editor.error = None;
            editor.status = None;
        }
        cx.notify();
    }

    fn editor_apply_modeline(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let raw = editor.modeline_input.read(cx).text().trim().to_string();
        let Some(idx) = editor.selected else { return };
        let editor = self.editor.as_mut().unwrap();
        if raw.is_empty() {
            editor.error = Some("Type a modeline, or choose None.".into());
        } else {
            if let Some(monitor) = editor.monitors.get_mut(idx) {
                monitor.modeline = raw.clone();
            }
            editor
                .modeline_input
                .update(cx, |input, cx| input.set_text(raw, cx));
            editor.error = None;
            editor.status = None;
        }
        cx.notify();
    }

    fn editor_ask_remove(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            editor.remove_confirm = editor
                .selected
                .and_then(|idx| editor.monitors.get(idx))
                .map(|monitor| monitor.name.clone());
        }
        cx.notify();
    }

    fn editor_cancel_remove(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            editor.remove_confirm = None;
        }
        cx.notify();
    }

    fn editor_confirm_remove(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let Some(idx) = editor.selected else { return };
        if idx >= editor.monitors.len() {
            return;
        }
        let removed = editor.monitors.remove(idx);
        editor.selected = if editor.monitors.is_empty() {
            None
        } else {
            Some(idx.min(editor.monitors.len() - 1))
        };
        editor.remove_confirm = None;
        editor.status = Some((
            format!("{} removed from the config. Save to apply.", removed.name),
            false,
        ));
        self.sync_editor_inputs(cx);
        cx.notify();
    }

    fn editor_toggle_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            editor.preview = !editor.preview;
        }
        cx.notify();
    }

    fn close_monitor_editor(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        self.screen = Screen::Main;
        cx.notify();
    }

    fn editor_save(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let content = monitors::generate_config(&editor.monitors);
        if content == editor.original_text {
            self.editor = None;
            self.screen = Screen::Main;
            self.toast = Some(Toast {
                text: "The greeter config is already up to date.".into(),
                kind: ToastKind::Info,
            });
            cx.notify();
            return;
        }
        let tmp = std::env::temp_dir().join(format!(
            "alyss-utilities-greeter-{}.kdl",
            std::process::id()
        ));
        if let Err(err) = fs::write(&tmp, &content) {
            if let Some(editor) = self.editor.as_mut() {
                editor.error = Some(format!("Could not prepare the new config: {err}"));
            }
            cx.notify();
            return;
        }
        if let Err(err) = monitors::validate_config_file(&tmp) {
            let _ = fs::remove_file(&tmp);
            if let Some(editor) = self.editor.as_mut() {
                editor.error = Some(format!(
                    "The new greeter config is not valid. Nothing was changed.\n{err}"
                ));
            }
            cx.notify();
            return;
        }
        let path = monitors::greeter_path();
        if path_writable(&path) {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match fs::write(&path, &content) {
                Ok(()) => {
                    let _ = fs::remove_file(&tmp);
                    let snapshot = self.editor.as_ref().unwrap().monitors.clone();
                    self.greeter.monitors = snapshot;
                    self.greeter.original_text = content;
                    self.editor = None;
                    self.screen = Screen::Main;
                    self.toast = Some(Toast {
                        text: format!(
                            "Saved {}. Log out or reboot to see the new login screen.",
                            path.display()
                        ),
                        kind: ToastKind::Success,
                    });
                }
                Err(err) => {
                    let _ = fs::remove_file(&tmp);
                    if let Some(editor) = self.editor.as_mut() {
                        editor.error = Some(format!(
                            "Could not write {}. Nothing was changed: {err}",
                            path.display()
                        ));
                    }
                }
            }
            cx.notify();
            return;
        }

        let snapshot = self.editor.as_ref().unwrap().monitors.clone();
        self.pending_save = Some(PendingMonitorsSave {
            content,
            snapshot,
            temp: tmp.clone(),
            path: path.clone(),
        });
        let success = format!(
            "Saved {}. Log out or reboot to see the new login screen.",
            path.display()
        );
        let mut plan = JobPlan::new(
            "Save login screen monitors",
            &format!("Saving {}", path.display()),
            &success,
            vec![
                "install".into(),
                "-D".into(),
                "-o".into(),
                "root".into(),
                "-g".into(),
                "root".into(),
                "-m".into(),
                "0644".into(),
                tmp.to_string_lossy().to_string(),
                path.to_string_lossy().to_string(),
            ],
        );
        plan.root = true;
        self.start_job(plan, JobKind::SaveMonitors, cx);
    }
}

fn exit_message(code: Option<i32>, logs: &[String]) -> String {
    match code {
        Some(126) => "Authorization was canceled.".into(),
        Some(127) => "The command could not be started. Check that it is installed.".into(),
        Some(0) => String::new(),
        Some(code) => {
            if let Some(line) = logs
                .iter()
                .rev()
                .map(|line| line.trim())
                .find(|line| line.starts_with('✗') || line.starts_with("Error"))
            {
                let text = line.trim_start_matches('✗').trim();
                if !text.is_empty() {
                    return text.trim_start_matches("Error:").trim().to_string();
                }
            }
            format!("The command exited with code {code}.")
        }
        None => "The command was stopped by a signal.".into(),
    }
}

fn path_writable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let mut probe = path.to_path_buf();
    while !probe.exists() {
        match probe.parent() {
            Some(parent) if parent != probe && !parent.as_os_str().is_empty() => {
                probe = parent.to_path_buf();
            }
            _ => break,
        }
    }
    let Ok(cpath) = std::ffi::CString::new(probe.as_os_str().as_bytes()) else {
        return false;
    };
    unsafe { libc::access(cpath.as_ptr(), libc::W_OK) == 0 }
}

impl Drop for AppView {
    fn drop(&mut self) {
        self.ctrl.terminate();
    }
}

// ---------------------------------------------------------------------------
// Rendering helpers
// ---------------------------------------------------------------------------

fn field_card(title: &'static str, current: Option<String>) -> Div {
    let header = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::BOLD)
                .text_color(rgba(t().text))
                .child(title),
        );
    let header = match current {
        Some(current) => header.child(
            div()
                .text_xs()
                .text_color(rgba(t().dim))
                .child(current),
        ),
        None => header,
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_xl()
        .border_1()
        .border_color(rgba(t().border))
        .bg(rgba(t().panel))
        .child(header)
}

fn info_line(text: impl Into<String>) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_2()
        .child(
            div()
                .text_xs()
                .text_color(rgba(t().dim_faint))
                .child("•"),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(rgba(t().dim))
                .child(text.into()),
        )
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

impl AppView {
    fn render_main(&self, scale: f32, cx: &mut Context<Self>) -> Div {
        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .pt_5()
            .pb_3()
            .bg(rgba(t().bg))
            .text_color(rgba(t().text))
            .child(
                div()
                    .w_full()
                    .max_w(px(720.0))
                    .px_4()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_4()
                            .child(img(rendered_image(AppImage::Icon, 72.0, scale)).size(px(72.0)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_3xl()
                                            .font_weight(FontWeight::BOLD)
                                            .child("Alyss Utilities"),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(rgba(t().dim))
                                            .child("Set up gaming and system tools with one click."),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(t().border))
                            .bg(rgba(t().panel))
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgba(t().dim))
                            .child("ALYSS"),
                    ),
            );

        if let Some(toast) = &self.toast {
            let (fg, bg, border) = match toast.kind {
                ToastKind::Success => (t().green, t().green_bg, t().green_border),
                ToastKind::Info => (t().text, t().panel, t().border_strong),
                ToastKind::Error => (t().red, t().red_bg, t().red_border),
            };
            root = root.child(
                div()
                    .id("toast")
                    .debug_selector(|| "toast".to_string())
                    .w_full()
                    .max_w(px(720.0))
                    .px_4()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _ev, _window, cx| {
                        this.toast = None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .p_3()
                            .rounded_xl()
                            .border_1()
                            .border_color(rgba(border))
                            .bg(rgba(bg))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .text_color(rgb(fg))
                                    .child(toast.text.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgba(t().dim))
                                    .child("dismiss"),
                            ),
                    ),
            );
        }

        let main_scroll = self.main_scroll.clone();
        let mut list = div()
            .id("utility-list")
            .w_full()
            .max_w(px(720.0))
            .flex_1()
            .min_h_0()
            .px_4()
            .pb_4()
            .flex()
            .flex_col()
            .gap_2()
            .overflow_y_scroll()
            .track_scroll(&main_scroll);

        for (heading, category) in [("Gaming", Category::Gaming), ("System", Category::System)] {
            list = list.child(
                div()
                    .mt_2()
                    .mb_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(6.0))
                            .rounded_full()
                            .bg(rgba(if category == Category::Gaming {
                                t().accent
                            } else {
                                t().green
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgba(t().dim))
                            .child(heading),
                    ),
            );
            for utility in Utility::ALL
                .iter()
                .copied()
                .filter(|utility| utility.category() == category)
            {
                let open = self.open_utility == Some(utility);
                let index = utility.index();
                let key = utility.key();
                let mut card = div()
                    .id(("utility-card", index))
                    .debug_selector(move || format!("utility-card-{key}"))
                    .flex()
                    .flex_col()
                    .rounded_2xl()
                    .border_1()
                    .border_color(rgba(if open {
                        t().border_strong
                    } else {
                        t().border
                    }))
                    .bg(rgba(if open {
                        t().panel_hover
                    } else {
                        t().panel
                    }));

                let header = div()
                    .id(("utility-name", index))
                    .debug_selector(move || format!("utility-name-{key}"))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px(px(16.0))
                    .py(px(13.0))
                    .rounded_2xl()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgba(t().panel_hover)))
                    .on_click(cx.listener(move |this, _ev, _window, cx| {
                        this.toggle_utility(utility, cx)
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .size(px(8.0))
                                    .rounded_full()
                                    .bg(rgba(if open { t().accent } else { t().border_strong })),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .child(utility.name()),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgba(t().dim))
                            .child(if open { "▾" } else { "▸" }),
                    );
                card = card.child(header);
                if open {
                    card = card.child(
                        div()
                            .id(("utility-popup", index))
                            .debug_selector(move || format!("utility-popup-{key}"))
                            .mx(px(10.0))
                            .mb(px(10.0))
                            .mt(px(2.0))
                            .p_4()
                            .rounded_xl()
                            .border_1()
                            .border_color(rgba(t().border_strong))
                            .bg(rgba(t().bg))
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgba(t().dim))
                                    .child(utility.description()),
                            )
                            .child(self.render_utility_section(utility, cx)),
                    );
                }
                list = list.child(card);
            }
        }

        list = list.child(
            div()
                .mt_3()
                .text_xs()
                .text_color(rgba(t().dim_faint))
                .child("Alyss Utilities runs the same tools as the ujust commands, without a terminal."),
        );

        root.child(list)
    }

    fn render_utility_section(&self, utility: Utility, cx: &mut Context<Self>) -> Div {
        match utility {
            Utility::CheckAntiCheat => div()
                .flex()
                .flex_col()
                .gap_2()
                .items_start()
                .child(info_line("The report shows every check with a clear pass or fail mark."))
                .child(info_line(
                    "You can set the missing kernel options or remove EAC's kernel options from the report.",
                ))
                .child(
                    button(
                        "run-check",
                        "Run the check",
                        ButtonKind::Primary,
                        true,
                        cx.listener(|this, _ev, _window, cx| this.start_check(cx)),
                    ),
                ),
            Utility::ContentManager | Utility::NoHesi => {
                let (label, id, action) = if utility == Utility::ContentManager {
                    ("Install Content Manager", "run-contentmanager", Utility::ContentManager)
                } else {
                    ("Install No Hesi Launcher", "run-nohesi", Utility::NoHesi)
                };
                let hint = if utility == Utility::ContentManager {
                    "Content Manager needs a clean Assetto Corsa prefix. If one already exists, the assistant asks before it deletes it."
                } else {
                    "No Hesi needs a prefix made with the latest GE-Proton. If an old prefix exists, the assistant asks before it deletes it."
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .items_start()
                    .child(info_line(hint))
                    .child(info_line(
                        "You start Assetto Corsa from Steam once during the setup. This window shows the steps and waits for you.",
                    ))
                    .child(
                        button(
                            id,
                            label,
                            ButtonKind::Primary,
                            true,
                            cx.listener(move |this, _ev, _window, cx| {
                                this.start_simple_script(action, cx)
                            }),
                        ),
                    )
            }
            Utility::ProtonGe => div()
                .flex()
                .flex_col()
                .gap_2()
                .items_start()
                .child(info_line(
                    "The latest release is downloaded into Steam's compatibilitytools.d folder.",
                ))
                .child(info_line("The download is about 600 MB and resumes if it stops."))
                .child(button(
                    "run-protonge",
                    "Install latest GE-Proton",
                    ButtonKind::Primary,
                    true,
                    cx.listener(|this, _ev, _window, cx| {
                        this.start_simple_script(Utility::ProtonGe, cx)
                    }),
                )),
            Utility::Deadband => div()
                .flex()
                .flex_col()
                .gap_2()
                .items_start()
                .child(info_line(
                    "Deadband is installed in your home folder with a menu entry and the deadband command.",
                ))
                .child(info_line(
                    "You are asked for the admin password once to add the device access rules.",
                ))
                .child(button(
                    "run-deadband",
                    "Install Deadband",
                    ButtonKind::Primary,
                    true,
                    cx.listener(|this, _ev, _window, cx| {
                        this.start_simple_script(Utility::Deadband, cx)
                    }),
                )),
            Utility::Handbrake => self.render_handbrake_section(cx),
            Utility::DiscordRpc => self.render_discord_rpc_section(cx),
            Utility::SecureBootKey => self.render_secure_boot_section(cx),
            Utility::FnMode => self.render_fnmode_section(cx),
            Utility::Hostname => self.render_hostname_section(cx),
            Utility::GreeterMonitors => self.render_greeter_section(cx),
        }
    }

    fn render_discord_rpc_section(&self, cx: &mut Context<Self>) -> Div {
        let mut col = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .child(info_line(
                "Every Flatpak app looks for the Discord RPC socket inside its own runtime folder. This tool links the socket of your Flatpak Discord client there, so apps like Sonora can show their activity in Discord.",
            ))
            .child(info_line(
                "The tool searches the installed Flatpak clients and the live sockets, adds the Flatpak override for every app, and recreates the link at every login.",
            ));

        let current = match &self.rpc_current {
            Some(id) => {
                let (name, live) = self
                    .rpc_clients
                    .iter()
                    .find(|c| &c.app_id == id)
                    .map(|c| (c.name.clone(), c.live))
                    .unwrap_or_else(|| (id.clone(), false));
                let state = if live {
                    "socket found"
                } else {
                    "socket not running"
                };
                format!("{name} ({state})")
            }
            None => "not set".to_string(),
        };
        col = col.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .p_3()
                .rounded_xl()
                .border_1()
                .border_color(rgba(t().border))
                .bg(rgba(t().panel))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgba(t().dim))
                        .child("Current Discord RPC link"),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgba(t().text))
                        .child(current),
                ),
        );

        if !self.rpc_loaded {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(rgba(t().dim))
                    .child("Searching Flatpak clients and sockets…"),
            );
        } else {
            let mut list = div()
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_xl()
                .border_1()
                .border_color(rgba(t().border))
                .bg(rgba(t().panel));
            for (index, client) in self.rpc_clients.iter().enumerate() {
                let selected = self.rpc_selected.as_deref() == Some(client.app_id.as_str());
                let status = if client.live {
                    "socket found"
                } else if client.installed {
                    "installed, not running"
                } else {
                    "not installed"
                };
                let status_color = if client.live { t().green } else { t().dim };
                let app_id = client.app_id.clone();
                let key = client.app_id.clone();
                let name = if client.builtin {
                    client.name.clone()
                } else {
                    format!("{} (other client)", client.name)
                };
                list = list.child(
                    div()
                        .id(("rpc-client", index))
                        .debug_selector(move || format!("rpc-client-{key}"))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded_xl()
                        .border_1()
                        .border_color(rgba(if selected { t().accent } else { t().border }))
                        .bg(rgba(if selected {
                            t().accent_disabled
                        } else {
                            t().panel
                        }))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(t().panel_hover)))
                        .on_click(cx.listener(move |this, _ev, _window, cx| {
                            this.select_rpc(app_id.clone(), cx)
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgba(t().text))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgba(t().dim))
                                        .child(client.app_id.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgba(status_color))
                                        .child(status),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgba(t().dim))
                                        .child(if selected { "●" } else { "○" }),
                                ),
                        ),
                );
            }
            col = col.child(list);
        }

        col = col.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgba(t().dim))
                        .child("Another Flatpak client"),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .child(text_field(self.rpc_custom_input.clone())),
                        )
                        .child(chip(
                            "rpc-add-custom",
                            "Add client",
                            false,
                            true,
                            cx.listener(|this, _ev, _window, cx| this.add_custom_rpc(cx)),
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgba(t().dim_faint))
                        .child("Type the Flatpak application ID, like org.example.Client. The tool checks its socket folders and shows it in the list."),
                ),
        );

        if let Some(error) = &self.rpc_error {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(rgba(t().red))
                    .child(error.clone()),
            );
        }

        col.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(chip(
                    "rpc-reload",
                    "Search again",
                    false,
                    true,
                    cx.listener(|this, _ev, _window, cx| {
                        this.reload_rpc();
                        cx.notify();
                    }),
                ))
                .child(button(
                    "rpc-apply",
                    "Apply Discord RPC link",
                    ButtonKind::Primary,
                    self.rpc_selected.is_some(),
                    cx.listener(|this, _ev, _window, cx| this.apply_rpc(cx)),
                )),
        )
    }

    fn render_handbrake_section(&self, cx: &mut Context<Self>) -> Div {
        let mut col = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(info_line(
                "The joystick stays on from boot, even when the handbrake is not connected.",
            ))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgba(t().dim))
                            .child("USB devices"),
                    )
                    .child(chip(
                        "handbrake-refresh",
                        "Refresh",
                        false,
                        true,
                        cx.listener(|this, _ev, _window, cx| this.refresh_usb(cx)),
                    )),
            );

        if !self.usb_loaded {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(rgba(t().dim))
                    .child("Loading USB devices…"),
            );
        } else if self.usb_devices.is_empty() {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(rgba(t().yellow))
                    .child("No USB devices found. Connect the handbrake and click Refresh."),
            );
        } else {
            let mut list = div()
                .id("usb-list")
                .w_full()
                .max_h(px(180.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1();
            for (index, device) in self.usb_devices.iter().enumerate() {
                let selected = self.handbrake_selected.as_deref() == Some(device.id.as_str());
                let device_id = device.id.clone();
                let dot = if selected {
                    div()
                        .size(px(16.0))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(t().accent))
                        .bg(rgba(t().accent))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(6.0)).rounded_full().bg(rgba(t().accent_fg)))
                } else {
                    div()
                        .size(px(16.0))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(t().border_strong))
                        .bg(rgba(t().check_off))
                };
                list = list.child(
                    div()
                        .id(("usb-device", index))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgba(if selected {
                            t().accent
                        } else {
                            t().border
                        }))
                        .bg(rgba(if selected {
                            t().panel_hover
                        } else {
                            t().panel
                        }))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(t().panel_hover)))
                        .on_click(cx.listener(move |this, _ev, _window, cx| {
                            this.select_usb(device_id.clone(), cx)
                        }))
                        .child(dot)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .child(device.id.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgba(t().dim))
                                        .child(device.label.clone()),
                                ),
                        ),
                );
            }
            col = col.child(list);
        }

        col = col.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgba(t().dim))
                        .child("Or type the device ID"),
                )
                .child(text_field(self.handbrake_input.clone()))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgba(t().dim_faint))
                        .child("Use four hex digits, a colon, then four hex digits, for example 1021:1888."),
                ),
        );

        if let Some(error) = &self.handbrake_error {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(rgba(t().red))
                    .child(error.clone()),
            );
        }

        col.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .justify_end()
                .child(button(
                    "handbrake-apply",
                    "Set up handbrake",
                    ButtonKind::Primary,
                    true,
                    cx.listener(|this, _ev, _window, cx| this.apply_handbrake(cx)),
                )),
        )
    }

    fn render_secure_boot_section(&self, cx: &mut Context<Self>) -> Div {
        let mut col = div().flex().flex_col().gap_2().items_start();
        if let Some(info) = &self.secure_boot_info {
            let mut boxed = div()
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded_xl()
                .border_1()
                .border_color(rgba(t().border))
                .bg(rgba(t().panel));
            for line in info.lines() {
                boxed = boxed.child(
                    div()
                        .text_xs()
                        .text_color(rgba(t().dim))
                        .child(line.trim().to_string()),
                );
            }
            col = col.child(boxed);
        } else {
            col = col.child(info_line(format!(
                "The key is at {}.",
                sysutil::SECURE_BOOT_KEY
            )));
        }
        col = col.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .p_3()
                .rounded_xl()
                .border_1()
                .border_color(rgba(t().border))
                .bg(rgba(t().panel))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgba(t().dim))
                        .child("MOK Manager password"),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgba(t().accent))
                        .child("universalblue"),
                ),
        );
        col = col
            .child(info_line("1. Enroll the key here."))
            .child(info_line("2. Reboot the computer."))
            .child(info_line(
                "3. In MOK Manager, choose Enroll MOK, Continue, Yes and enter universalblue.",
            ))
            .child(info_line(
                "4. Enable Secure Boot in the firmware settings if it is off.",
            ))
            .child(
                button(
                    "run-secureboot",
                    "Enroll Secure Boot key",
                    ButtonKind::Primary,
                    true,
                    cx.listener(|this, _ev, _window, cx| this.enroll_secure_boot_key(cx)),
                ),
            );
        col
    }

    fn render_fnmode_section(&self, cx: &mut Context<Self>) -> Div {
        let mut col = div().flex().flex_col().gap_2().items_start();
        if let Some(status) = &self.fnmode {
            let next_boot = if status.on_cmdline {
                "hid_apple.fnmode=2 is set".to_string()
            } else if let Some(other) = &status.other_cmdline_value {
                format!("hid_apple.fnmode={other} (will be replaced)")
            } else {
                "Not set".to_string()
            };
            let running = match status.running.as_deref() {
                Some("2") => "fnmode=2 (active)".to_string(),
                Some(value) => format!("fnmode={value}"),
                None => "hid_apple module not loaded".to_string(),
            };
            col = col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(rgba(t().border))
                    .bg(rgba(t().panel))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgba(t().dim))
                                    .child("Next boot"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgba(if status.on_cmdline {
                                        t().green
                                    } else {
                                        t().text
                                    }))
                                    .child(next_boot),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgba(t().dim))
                                    .child("Running kernel"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgba(if status.running.as_deref() == Some("2") {
                                        t().green
                                    } else {
                                        t().text
                                    }))
                                    .child(running),
                            ),
                    ),
            );
            if status.on_cmdline && status.running.as_deref() == Some("2") {
                col = col.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgba(t().green))
                                .child("✓"),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgba(t().dim))
                                .child("The F1-F12 keys already work as function keys."),
                        ),
                );
            }
        }
        col = col
            .child(info_line(
                "hid_apple.fnmode=2 makes F1-F12 work as function keys. It applies to this session and to every boot.",
            ))
            .child(button(
                "run-fnmode",
                "Set function keys",
                ButtonKind::Primary,
                true,
                cx.listener(|this, _ev, _window, cx| this.run_fnmode(cx)),
            ));
        col
    }

    fn render_hostname_section(&self, cx: &mut Context<Self>) -> Div {
        let mut col = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .p_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(rgba(t().border))
                    .bg(rgba(t().panel))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgba(t().dim))
                            .child("Current hostname"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgba(t().text))
                            .child(self.hostname_current.clone()),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgba(t().dim))
                            .child("New hostname"),
                    )
                    .child(text_field(self.hostname_input.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgba(t().dim_faint))
                            .child("Use letters, digits and hyphens, up to 64 characters."),
                    ),
            );
        if let Some(error) = &self.hostname_error {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(rgba(t().red))
                    .child(error.clone()),
            );
        }
        col.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .justify_end()
                .child(button(
                    "hostname-apply",
                    "Change hostname",
                    ButtonKind::Primary,
                    true,
                    cx.listener(|this, _ev, _window, cx| this.apply_hostname(cx)),
                )),
        )
    }

    fn render_greeter_section(&self, cx: &mut Context<Self>) -> Div {
        let mut col = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(info_line(
                "These settings change the login screen only, not the desktop.",
            ));

        if self.greeter_loading {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(rgba(t().dim))
                    .child("Loading monitors…"),
            );
        } else {
            if let Some(error) = &self.greeter.error {
                col = col.child(
                    div()
                        .w_full()
                        .p_3()
                        .rounded_xl()
                        .border_1()
                        .border_color(rgba(t().red_border))
                        .bg(rgba(t().red_bg))
                        .text_xs()
                        .text_color(rgba(t().red))
                        .child(error.clone()),
                );
            }
            if self.greeter.monitors.is_empty() {
                col = col.child(
                    div()
                        .text_xs()
                        .text_color(rgba(t().dim))
                        .child("No monitor blocks are set. Niri uses the automatic layout."),
                );
            } else {
                let mut list = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(rgba(t().border))
                    .bg(rgba(t().panel));
                for monitor in &self.greeter.monitors {
                    list = list.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgba(t().text))
                                    .child(monitor.name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgba(t().dim))
                                    .child(monitor.summary()),
                            ),
                    );
                }
                col = col.child(list);
            }
        }

        col.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(chip(
                    "greeter-reload",
                    "Reload monitors",
                    false,
                    !self.greeter_loading,
                    cx.listener(|this, _ev, _window, cx| this.load_greeter_data(cx)),
                ))
                .child(button(
                    "open-monitors",
                    "Open monitor configuration",
                    ButtonKind::Primary,
                    !self.greeter_loading,
                    cx.listener(|this, _ev, _window, cx| this.open_monitor_editor(cx)),
                )),
        )
    }

    // -----------------------------------------------------------------------
    // Progress popup
    // -----------------------------------------------------------------------

    fn render_progress(&self, scale: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = t();
        let running = matches!(self.job_status, RunStatus::Running);
        let cancelled = matches!(self.job_status, RunStatus::Cancelled);
        let success = matches!(self.job_status, RunStatus::Finished)
            && self.job_exit_error.is_none()
            && self.job_code == Some(0);
        let elapsed = self.job_started.elapsed().as_secs_f32();

        let (status_label, status_color, title, subtitle) = if running {
            (
                "RUNNING",
                theme.accent,
                self.job_title.clone(),
                self.job_subtitle.clone(),
            )
        } else if cancelled {
            (
                "CANCELED",
                theme.yellow,
                format!("{} canceled", self.job_title),
                "The command stopped before it finished. Nothing else was changed."
                    .to_string(),
            )
        } else if success {
            (
                "COMPLETE",
                theme.green,
                format!("{} complete", self.job_title),
                self.job_success_message.clone(),
            )
        } else {
            (
                "ERRORS",
                theme.red,
                format!("{} finished with errors", self.job_title),
                self.job_exit_error.clone().unwrap_or_else(|| {
                    "The command finished with errors. Read the details below.".into()
                }),
            )
        };

        let job_scroll = self.job_log_scroll.clone();
        let mut body = div()
            .id("progress-body")
            .flex()
            .flex_col()
            .gap_3()
            .px(px(24.0))
            .pb(px(6.0))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.job_body_scroll.clone());

        if running {
            let bar_fraction = 0.24 + 0.22 * (elapsed * 2.4).sin().abs();
            let mut hero = div()
                .flex_none()
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .rounded_2xl()
                .border_1()
                .border_color(rgba(theme.border_strong))
                .bg(rgba(theme.panel))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgba(theme.dim))
                                        .child("In progress"),
                                )
                                .child(
                                    div()
                                        .text_lg()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgba(theme.text))
                                        .child(if self.job_subtitle.is_empty() {
                                            self.job_title.clone()
                                        } else {
                                            self.job_subtitle.clone()
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_2xl()
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgba(theme.accent))
                                .child(format_elapsed(elapsed)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(10.0))
                        .rounded_full()
                        .bg(rgba(theme.check_off))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .w(relative(bar_fraction.clamp(0.02, 1.0)))
                                .bg(linear_gradient(
                                    90.0,
                                    linear_color_stop(rgba(theme.accent_top), 0.0),
                                    linear_color_stop(rgba(theme.accent_bottom), 1.0),
                                )),
                        ),
                );

            if let Some(prompt) = &self.job_prompt {
                let (yes_label, no_label) = match prompt.kind {
                    PromptKind::YesNo => ("Yes", "No"),
                    PromptKind::Continue => ("Continue", "Stop"),
                };
                hero = hero.child(
                    div()
                        .id("job-prompt")
                        .debug_selector(|| "job-prompt".to_string())
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_3()
                        .rounded_xl()
                        .border_1()
                        .border_color(rgba(theme.yellow_border))
                        .bg(rgba(theme.yellow_bg))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgba(theme.yellow))
                                .child("ACTION NEEDED"),
                        )
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgba(theme.text))
                                .child(prompt.question.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(button(
                                    "prompt-yes",
                                    yes_label,
                                    ButtonKind::Primary,
                                    true,
                                    cx.listener(|this, _ev, _window, cx| {
                                        this.answer_prompt(true, cx)
                                    }),
                                ))
                                .child(button(
                                    "prompt-no",
                                    no_label,
                                    if matches!(prompt.kind, PromptKind::Continue) {
                                        ButtonKind::Danger
                                    } else {
                                        ButtonKind::Secondary
                                    },
                                    true,
                                    cx.listener(|this, _ev, _window, cx| {
                                        this.answer_prompt(false, cx)
                                    }),
                                )),
                        ),
                );
            }
            body = body.child(hero);
        } else {
            let (fg, bg, border, glyph) = if cancelled {
                (theme.yellow, theme.yellow_bg, theme.yellow_border, "■")
            } else if success {
                (theme.green, theme.green_bg, theme.green_border, "✓")
            } else {
                (theme.red, theme.red_bg, theme.red_border, "✗")
            };
            body = body.child(
                div()
                    .flex_none()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_3()
                    .p_4()
                    .rounded_2xl()
                    .border_1()
                    .border_color(rgba(border))
                    .bg(rgba(bg))
                    .child(
                        div()
                            .text_xl()
                            .text_color(rgba(fg))
                            .child(glyph),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgba(fg))
                                    .child(if cancelled {
                                        "Canceled"
                                    } else if success {
                                        "Complete"
                                    } else {
                                        "Finished with errors"
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgba(if success || cancelled {
                                        theme.text
                                    } else {
                                        theme.red
                                    }))
                                    .child(subtitle.clone()),
                            ),
                    ),
            );
        }

        if self.job_show_details {
            let start = self.job_logs.len().saturating_sub(200);
            let lines: Vec<String> = self.job_logs[start..]
                .iter()
                .map(|line| {
                    if line.is_empty() {
                        " ".to_string()
                    } else {
                        line.clone()
                    }
                })
                .collect();
            body = body.child(
                div()
                    .id("progress-log")
                    .debug_selector(|| "progress-log".to_string())
                    .flex_none()
                    .w_full()
                    .h(px(170.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .overflow_y_scroll()
                    .track_scroll(&job_scroll)
                    .bg(rgba(theme.panel))
                    .border_1()
                    .border_color(rgba(theme.border))
                    .rounded_xl()
                    .p_3()
                    .text_xs()
                    .text_color(rgba(theme.dim))
                    .children(lines.into_iter().map(|line| div().child(line))),
            );
        }

        let mut footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .px(px(24.0))
            .pt(px(10.0))
            .pb(px(20.0));
        footer = footer.child(
            div()
                .id("progress-details-toggle")
                .debug_selector(|| "progress-details-toggle".to_string())
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px(px(8.0))
                .py(px(6.0))
                .rounded_lg()
                .cursor_pointer()
                .hover(|style| style.bg(rgba(theme.panel_hover)))
                .on_click(cx.listener(|this, _ev, _window, cx| {
                    this.job_show_details = !this.job_show_details;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgba(theme.dim))
                        .child(if self.job_show_details {
                            "▾ Hide details"
                        } else {
                            "▸ Show details"
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgba(theme.dim_faint))
                        .child(format!("{} log lines", self.job_logs.len())),
                ),
        );
        let actions = if running {
            div().child(button(
                "progress-cancel",
                "Cancel",
                ButtonKind::Danger,
                true,
                cx.listener(|this, _ev, _window, cx| this.cancel_job(cx)),
            ))
        } else {
            div().child(button(
                "progress-close",
                "Close",
                ButtonKind::Primary,
                true,
                cx.listener(|this, _ev, _window, cx| this.finish_job(cx)),
            ))
        };
        footer = footer.child(actions);

        div()
            .id("progress-card")
            .debug_selector(|| "progress-card".to_string())
            .w(px(700.0))
            .h(px(640.0))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .text_color(rgba(theme.text))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .px(px(24.0))
                    .pt(px(20.0))
                    .pb(px(14.0))
                    .child(img(rendered_image(AppImage::Icon, 44.0, scale)).size(px(44.0)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgba(theme.text))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgba(theme.dim))
                                    .child(if running {
                                        "Alyss Utilities is running the command. You can keep this window open."
                                    } else {
                                        "Alyss Utilities"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(theme.border))
                            .bg(rgba(theme.check_off))
                            .child(div().size(px(8.0)).rounded_full().bg(rgba(status_color)))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgba(status_color))
                                    .child(status_label),
                            ),
                    ),
            )
            .child(body)
            .child(footer)
    }

    // -----------------------------------------------------------------------
    // Anti-cheat report popup
    // -----------------------------------------------------------------------

    fn render_check_report(&self, scale: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = t();
        let Some(report) = &self.check_report else {
            return div().id("check-empty");
        };
        let failed = report.failed();
        let passed = report.passed();
        let has_items = !report.items.is_empty();
        let (status_label, status_color) = if report.error.is_some() && !has_items {
            ("ERROR", theme.red)
        } else if failed > 0 {
            ("FAILED", theme.red)
        } else if has_items {
            ("PASSED", theme.green)
        } else {
            ("DONE", theme.dim)
        };

        let check_scroll = self.check_scroll.clone();
        let mut body = div()
            .id("check-body")
            .flex()
            .flex_col()
            .gap_3()
            .px(px(24.0))
            .pb(px(8.0))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&check_scroll);

        if let Some(error) = &report.error {
            body = body.child(
                div()
                    .w_full()
                    .p_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(rgba(theme.red_border))
                    .bg(rgba(theme.red_bg))
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_2()
                    .child(div().text_sm().text_color(rgba(theme.red)).child("✗"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(rgba(theme.red))
                            .child(error.clone()),
                    ),
            );
        }

        if has_items {
            let summary_color = if failed > 0 { theme.red } else { theme.green };
            let summary_bg = if failed > 0 {
                theme.red_bg
            } else {
                theme.green_bg
            };
            let summary_border = if failed > 0 {
                theme.red_border
            } else {
                theme.green_border
            };
            let headline = if report.summary.is_empty() {
                format!("{passed} checks passed, {failed} failed")
            } else {
                report.summary.clone()
            };
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(rgba(summary_border))
                    .bg(rgba(summary_bg))
                    .child(
                        div()
                            .text_lg()
                            .text_color(rgba(summary_color))
                            .child(if failed > 0 { "✗" } else { "✓" }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgba(summary_color))
                            .child(headline),
                    ),
            );
            for item in &report.items {
                let (glyph, color) = match item.status {
                    CheckStatus::Pass => ("✓", theme.green),
                    CheckStatus::Fail => ("✗", theme.red),
                    CheckStatus::Warn => ("!", theme.yellow),
                };
                let mut info = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgba(theme.text))
                            .child(item.title.clone()),
                    );
                let details = item.details.clone();
                for detail in details {
                    info = info.child(
                        div()
                            .text_xs()
                            .text_color(rgba(if item.status == CheckStatus::Fail {
                                theme.red
                            } else {
                                theme.dim
                            }))
                            .child(detail),
                    );
                }
                let card = div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_3()
                    .p_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(rgba(theme.border))
                    .bg(rgba(theme.panel))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgba(color))
                            .child(glyph),
                    )
                    .child(info);
                body = body.child(card);
            }
        } else if report.error.is_none() {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(rgba(theme.dim))
                    .child("No check results were found."),
            );
        }

        if !report.notes.is_empty() {
            let mut notes = div()
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded_xl()
                .border_1()
                .border_color(rgba(theme.border))
                .bg(rgba(theme.panel))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgba(theme.dim))
                        .child("Notes"),
                );
            for note in &report.notes {
                notes = notes.child(
                    div()
                        .text_xs()
                        .text_color(rgba(theme.dim))
                        .child(note.clone()),
                );
            }
            body = body.child(notes);
        }

        let footer = if let Some(action) = self.check_confirm {
            let text = match action {
                CheckAction::Set => "Set EAC's kernel options for the next boot? Lockdown also turns off hibernation and blocks tools that write to /dev/mem, /dev/port or CPU registers. You must reboot to apply them.",
                CheckAction::Unset => "Remove EAC's kernel options? EAC Linux v2 games will not run without them. You must reboot to apply it.",
            };
            div()
                .flex()
                .flex_col()
                .gap_3()
                .px(px(24.0))
                .pt(px(10.0))
                .pb(px(20.0))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgba(theme.yellow))
                        .child(text),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap_3()
                        .child(button(
                            "check-confirm-cancel",
                            "Cancel",
                            ButtonKind::Secondary,
                            true,
                            cx.listener(|this, _ev, _window, cx| {
                                this.check_confirm = None;
                                cx.notify();
                            }),
                        ))
                        .child(button(
                            "check-confirm-ok",
                            match action {
                                CheckAction::Set => "Yes, set kernel options",
                                CheckAction::Unset => "Yes, remove kernel options",
                            },
                            if action == CheckAction::Unset {
                                ButtonKind::Danger
                            } else {
                                ButtonKind::Primary
                            },
                            true,
                            cx.listener(move |this, _ev, _window, cx| {
                                this.run_check_action(action, cx)
                            }),
                        )),
                )
        } else {
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .px(px(24.0))
                .pt(px(10.0))
                .pb(px(20.0))
                .child(
                    button(
                        "check-close",
                        "Close",
                        ButtonKind::Secondary,
                        true,
                        cx.listener(|this, _ev, _window, cx| this.close_check_report(cx)),
                    )
                    .px(px(12.0)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            button(
                                "check-unset",
                                "Remove kernel options",
                                ButtonKind::Danger,
                                has_items,
                                cx.listener(|this, _ev, _window, cx| {
                                    this.check_confirm = Some(CheckAction::Unset);
                                    cx.notify();
                                }),
                            )
                            .px(px(12.0)),
                        )
                        .child(
                            button(
                                "check-set",
                                "Set missing kernel options",
                                ButtonKind::Primary,
                                report.can_set_kargs,
                                cx.listener(|this, _ev, _window, cx| {
                                    this.check_confirm = Some(CheckAction::Set);
                                    cx.notify();
                                }),
                            )
                            .px(px(12.0)),
                        )
                        .child(
                            button(
                                "check-again",
                                "Check again",
                                ButtonKind::Secondary,
                                true,
                                cx.listener(|this, _ev, _window, cx| this.start_check(cx)),
                            )
                            .px(px(12.0)),
                        ),
                )
        };

        div()
            .id("check-card")
            .debug_selector(|| "check-card".to_string())
            .w(px(720.0))
            .h(px(580.0))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .text_color(rgba(theme.text))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .px(px(24.0))
                    .pt(px(20.0))
                    .pb(px(14.0))
                    .child(img(rendered_image(AppImage::Icon, 44.0, scale)).size(px(44.0)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgba(theme.text))
                                    .child("Anti-cheat check"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgba(theme.dim))
                                    .child("Easy Anti-Cheat Linux v2 readiness report"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(theme.border))
                            .bg(rgba(theme.check_off))
                            .child(div().size(px(8.0)).rounded_full().bg(rgba(status_color)))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgba(status_color))
                                    .child(status_label),
                            ),
                    ),
            )
            .child(body)
            .child(footer)
    }

    // -----------------------------------------------------------------------
    // Monitor editor popup
    // -----------------------------------------------------------------------

    fn render_monitors(&self, scale: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(editor) = &self.editor else {
            return div().id("monitors-empty");
        };
        let theme = t();
        let path = monitors::greeter_path();
        let content = monitors::generate_config(&editor.monitors);
        let changed = content != editor.original_text;

        let body: Div = if editor.preview {
            let preview_scroll = self.preview_scroll.clone();
            let mut code = div()
                .id("monitor-preview")
                .debug_selector(|| "monitor-preview".to_string())
                .w_full()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&preview_scroll)
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded_xl()
                .border_1()
                .border_color(rgba(theme.border))
                .bg(rgba(theme.term_bg))
                .text_xs()
                .text_color(rgba(theme.term_text));
            for line in content.lines() {
                code = code.child(
                    div().child(if line.is_empty() {
                        " ".to_string()
                    } else {
                        line.to_string()
                    }),
                );
            }
            div()
                .flex()
                .flex_col()
                .gap_2()
                .flex_1()
                .min_h_0()
                .p_4()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgba(theme.text))
                        .child("Greeter config preview"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgba(theme.dim))
                        .child(format!("This is the file that will be saved to {}", path.display())),
                )
                .child(code)
        } else {
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .child(self.render_monitor_sidebar(cx))
                .child(self.render_monitor_editor_pane(cx))
        };

        div()
            .id("monitors-editor")
            .debug_selector(|| "monitors-editor".to_string())
            .w(px(780.0))
            .h(px(624.0))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .text_color(rgba(theme.text))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .px(px(20.0))
                    .pt(px(16.0))
                    .pb(px(12.0))
                    .child(img(rendered_image(AppImage::Icon, 40.0, scale)).size(px(40.0)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Login screen monitors"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgba(theme.dim))
                                    .child("These settings change the Mandara login screen only, not the desktop."),
                            ),
                    ),
            )
            .child(body)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px(px(20.0))
                    .pt(px(10.0))
                    .pb(px(16.0))
                    .border_t_1()
                    .border_color(rgba(theme.border))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .id("monitors-preview-wrap")
                                    .debug_selector(|| "monitors-preview".to_string())
                                    .child(chip(
                                        "monitors-preview",
                                        if editor.preview {
                                            "Back to editor"
                                        } else {
                                            "Preview config"
                                        },
                                        editor.preview,
                                        true,
                                        cx.listener(|this, _ev, _window, cx| {
                                            this.editor_toggle_preview(cx)
                                        }),
                                    )),
                            )
                            .child(if changed {
                                div()
                                    .text_xs()
                                    .text_color(rgba(theme.yellow))
                                    .child("Unsaved changes")
                            } else {
                                div()
                                    .text_xs()
                                    .text_color(rgba(theme.dim_faint))
                                    .child("No changes")
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(button(
                                "monitors-close",
                                "Close",
                                ButtonKind::Secondary,
                                true,
                                cx.listener(|this, _ev, _window, cx| {
                                    this.close_monitor_editor(cx)
                                }),
                            ))
                            .child(button(
                                "monitors-save",
                                "Save",
                                ButtonKind::Primary,
                                true,
                                cx.listener(|this, _ev, _window, cx| this.editor_save(cx)),
                            )),
                    ),
            )
    }

    fn render_monitor_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let theme = t();
        let Some(editor) = &self.editor else {
            return div();
        };
        let mut list = div()
            .id("monitor-list")
            .flex()
            .flex_col()
            .gap_2()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&editor.sidebar_scroll.clone());
        for (index, monitor) in editor.monitors.iter().enumerate() {
            let selected = editor.selected == Some(index);
            let live = self
                .greeter
                .live
                .iter()
                .find(|output| output.name == monitor.name);
            let mut item = div()
                .id(("monitor-item", index))
                .debug_selector(move || format!("monitor-item-{index}"))
                .flex()
                .flex_col()
                .gap_1()
                .p(px(10.0))
                .rounded_xl()
                .border_1()
                .border_color(rgba(if selected {
                    theme.accent
                } else {
                    theme.border
                }))
                .bg(rgba(if selected {
                    theme.panel_hover
                } else {
                    theme.panel
                }))
                .cursor_pointer()
                .hover(|s| s.bg(rgba(theme.panel_hover)))
                .on_click(cx.listener(move |this, _ev, _window, cx| {
                    this.editor_select(index, cx)
                }))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .child(monitor.name.clone()),
                        )
                        .child(if !monitor.enabled {
                            div()
                                .text_xs()
                                .text_color(rgba(theme.dim))
                                .child("off")
                        } else {
                            div()
                                .text_xs()
                                .text_color(rgba(if live.is_some() {
                                    theme.green
                                } else {
                                    theme.dim_faint
                                }))
                                .child(if live.is_some() { "connected" } else { "not connected" })
                        }),
                );
            if let Some(output) = live {
                if !output.meta().is_empty() {
                    item = item.child(
                        div()
                            .text_xs()
                            .text_color(rgba(theme.dim))
                            .child(output.meta()),
                    );
                }
            }
            if monitor.enabled {
                item = item.child(
                    div()
                        .text_xs()
                        .text_color(rgba(theme.dim))
                        .child(monitor.summary()),
                );
            }
            list = list.child(item);
        }
        if editor.monitors.is_empty() {
            list = list.child(
                div()
                    .text_xs()
                    .text_color(rgba(theme.dim))
                    .child("No monitors in the config. Add one below or save to use the automatic layout."),
            );
        }

        let candidates: Vec<usize> = self
            .greeter
            .live
            .iter()
            .enumerate()
            .filter(|(_, output)| {
                !editor.monitors.iter().any(|monitor| {
                    monitor.name.eq_ignore_ascii_case(&output.name)
                })
            })
            .map(|(index, _)| index)
            .collect();

        let mut add_box = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(rgba(theme.border))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgba(theme.dim))
                    .child("Add a monitor"),
            );
        if !candidates.is_empty() {
            let mut chips = div().flex().flex_row().flex_wrap().gap_1();
            for live_index in candidates {
                let output = &self.greeter.live[live_index];
                let name = output.name.clone();
                let label = if output.meta().is_empty() {
                    format!("+ {}", output.name)
                } else {
                    format!("+ {} · {}", output.name, output.meta())
                };
                chips = chips.child(chip(
                    ("monitor-candidate", live_index),
                    label,
                    false,
                    true,
                    cx.listener(move |this, _ev, _window, cx| {
                        this.editor_add_named(&name.clone(), cx)
                    }),
                ));
            }
            add_box = add_box.child(chips);
        }
        add_box = add_box
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(text_field(editor.add_name.clone())))
                    .child(
                        button(
                            "monitor-add-btn",
                            "Add",
                            ButtonKind::Primary,
                            true,
                            cx.listener(|this, _ev, _window, cx| this.editor_add_input(cx)),
                        )
                        .px(px(12.0))
                        .py(px(6.0))
                        .text_xs(),
                    ),
            );
        if let Some(error) = &editor.add_error {
            add_box = add_box.child(
                div()
                    .text_xs()
                    .text_color(rgba(theme.red))
                    .child(error.clone()),
            );
        }

        div()
            .w(px(236.0))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .border_r_1()
            .border_color(rgba(theme.border))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgba(theme.dim))
                            .child("Monitors"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgba(theme.dim_faint))
                            .child(format!("{}", editor.monitors.len())),
                    ),
            )
            .child(list)
            .child(add_box)
    }

    fn render_monitor_editor_pane(&self, cx: &mut Context<Self>) -> Div {
        let theme = t();
        let Some(editor) = &self.editor else {
            return div();
        };
        let Some(index) = editor.selected else {
            return div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgba(theme.dim))
                        .child("Select a monitor or add one to change its settings."),
                );
        };
        let Some(monitor) = editor.monitors.get(index).cloned() else {
            return div();
        };
        let live = self
            .greeter
            .live
            .iter()
            .find(|output| output.name == monitor.name)
            .cloned();

        let mut col = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .flex_1()
            .min_w_0()
            .min_h_0();
        if let Some(status) = &editor.status {
            col = col.child(
                div()
                    .w_full()
                    .p_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgba(if status.1 {
                        theme.red_border
                    } else {
                        theme.green_border
                    }))
                    .bg(rgba(if status.1 {
                        theme.red_bg
                    } else {
                        theme.green_bg
                    }))
                    .text_xs()
                    .text_color(rgba(if status.1 {
                        theme.red
                    } else {
                        theme.green
                    }))
                    .child(status.0.clone()),
            );
        }
        if let Some(error) = &editor.error {
            col = col.child(
                div()
                    .w_full()
                    .p_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(rgba(theme.red_border))
                    .bg(rgba(theme.red_bg))
                    .text_xs()
                    .text_color(rgba(theme.red))
                    .child(error.clone()),
            );
        }

        let mut scroll_col = div()
            .flex()
            .flex_col()
            .gap_3()
            .pr_1();

        // Monitor toggles
        scroll_col = scroll_col.child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .p_3()
                        .rounded_xl()
                        .border_1()
                        .border_color(rgba(theme.border))
                        .bg(rgba(theme.panel))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .child(monitor.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgba(theme.dim))
                                        .child(if monitor.enabled {
                                            "Monitor on"
                                        } else {
                                            "Monitor off"
                                        }),
                                ),
                        )
                        .child(toggle(
                            "monitor-enabled",
                            monitor.enabled,
                            cx.listener(|this, _ev, _window, cx| {
                                this.editor_toggle_enabled(cx)
                            }),
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .p_3()
                        .rounded_xl()
                        .border_1()
                        .border_color(rgba(theme.border))
                        .bg(rgba(theme.panel))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .child("Focus at startup"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgba(theme.dim))
                                        .child(if monitor.focus { "On" } else { "Off" }),
                                ),
                        )
                        .child(toggle(
                            "monitor-focus",
                            monitor.focus,
                            cx.listener(|this, _ev, _window, cx| {
                                this.editor_toggle_focus(cx)
                            }),
                        )),
                ),
        );

        // Live info
        let live_note = match &live {
            Some(output) => {
                let meta = output.meta();
                let mut note = format!("Niri now: {}", output.current_desc());
                if !meta.is_empty() {
                    note = format!("Connected now: {meta}. {note}");
                }
                let vrr = if output.vrr_supported {
                    "Variable refresh rate: supported"
                } else {
                    "Variable refresh rate: not supported"
                };
                format!("{note}. {vrr}.")
            }
            None => "Connected now: no (not detected in this Niri session).".to_string(),
        };
        scroll_col = scroll_col.child(
            div()
                .text_xs()
                .text_color(rgba(theme.dim))
                .child(live_note),
        );

        // Mode
        let mut mode_body = div().flex().flex_col().gap_2().child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .child(chip(
                    "monitor-mode-auto",
                    "Automatic",
                    monitor.mode.is_empty() && !monitor.mode_custom,
                    true,
                    cx.listener(|this, _ev, _window, cx| this.editor_set_mode(None, cx)),
                ))
                .children(live.iter().flat_map(|output| {
                    output.modes.iter().enumerate().map(|(i, live_mode)| {
                        let mut label = live_mode.mode.clone();
                        if live_mode.preferred && live_mode.current {
                            label.push_str(" (preferred, current session)");
                        } else if live_mode.preferred {
                            label.push_str(" (preferred)");
                        } else if live_mode.current {
                            label.push_str(" (current session)");
                        }
                        let value = live_mode.mode.clone();
                        let selected = monitor.mode == value && !monitor.mode_custom;
                        chip(
                            ("monitor-mode", i),
                            label,
                            selected,
                            true,
                            cx.listener(move |this, _ev, _window, cx| {
                                this.editor_set_mode(Some(value.clone()), cx)
                            }),
                        )
                    })
                })),
        );
        if live.is_none() {
            mode_body = mode_body.child(
                div()
                    .text_xs()
                    .text_color(rgba(theme.dim))
                    .child("Connect the monitor in Niri to list its modes."),
            );
        }
        mode_body = mode_body
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(text_field(editor.mode_input.clone())))
                    .child(chip(
                        "monitor-mode-custom-flag",
                        "custom=true",
                        editor.mode_custom_toggle,
                        true,
                        cx.listener(|this, _ev, _window, cx| {
                            this.editor_toggle_mode_custom(cx)
                        }),
                    ))
                    .child(
                        button(
                            "editor-mode-apply",
                            "Use mode",
                            ButtonKind::Secondary,
                            true,
                            cx.listener(|this, _ev, _window, cx| this.editor_apply_mode(cx)),
                        )
                        .px(px(12.0))
                        .py(px(6.0))
                        .text_xs(),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgba(theme.dim_faint))
                    .child("WxH or WxH@refresh, for example 2560x1440 or 2560x1440@144.000. Custom modes need custom=true and a refresh rate."),
            );
        scroll_col = scroll_col.child(
            field_card("Mode", Some(monitor.mode_desc())).child(mode_body),
        );

        // Scale
        let mut scale_chips = div().flex().flex_row().flex_wrap().gap_1().child(chip(
            "monitor-scale-auto",
            "Automatic",
            monitor.scale.is_empty(),
            true,
            cx.listener(|this, _ev, _window, cx| this.editor_set_scale(None, cx)),
        ));
        for (i, preset) in SCALE_PRESETS.iter().enumerate() {
            let value = preset.to_string();
            let selected = monitor.scale == value;
            scale_chips = scale_chips.child(chip(
                ("monitor-scale", i),
                value.clone(),
                selected,
                true,
                cx.listener(move |this, _ev, _window, cx| {
                    this.editor_set_scale(Some(value.clone()), cx)
                }),
            ));
        }
        let scale_body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(scale_chips)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(text_field(editor.scale_input.clone())))
                    .child(
                        button(
                            "editor-scale-apply",
                            "Use scale",
                            ButtonKind::Secondary,
                            true,
                            cx.listener(|this, _ev, _window, cx| this.editor_apply_scale(cx)),
                        )
                        .px(px(12.0))
                        .py(px(6.0))
                        .text_xs(),
                    ),
            );
        scroll_col = scroll_col.child(
            field_card("Scale", Some(monitor.scale_desc())).child(scale_body),
        );

        // Rotation and flip
        let mut transform_chips = div().flex().flex_row().flex_wrap().gap_1();
        let current_transform = monitor.transform_desc();
        for (i, (value, label)) in TRANSFORMS.iter().enumerate() {
            let selected = current_transform == *value;
            transform_chips = transform_chips.child(chip(
                ("monitor-transform", i),
                *label,
                selected,
                true,
                cx.listener(move |this, _ev, _window, cx| {
                    this.editor_set_transform(value, cx)
                }),
            ));
        }
        scroll_col = scroll_col.child(
            field_card("Rotation and flip", Some(monitor.transform_desc())).child(transform_chips),
        );

        // Position
        let position_body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().flex_row().gap_1().child(chip(
                    "monitor-position-auto",
                    "Automatic",
                    monitor.pos_x.is_empty() || monitor.pos_y.is_empty(),
                    true,
                    cx.listener(|this, _ev, _window, cx| this.editor_set_position_auto(cx)),
                )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgba(theme.dim))
                            .child("X"),
                    )
                    .child(div().w(px(96.0)).child(text_field(editor.pos_x_input.clone())))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgba(theme.dim))
                            .child("Y"),
                    )
                    .child(div().w(px(96.0)).child(text_field(editor.pos_y_input.clone())))
                    .child(
                        button(
                            "editor-position-apply",
                            "Use position",
                            ButtonKind::Secondary,
                            true,
                            cx.listener(|this, _ev, _window, cx| this.editor_apply_position(cx)),
                        )
                        .px(px(12.0))
                        .py(px(6.0))
                        .text_xs(),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgba(theme.dim_faint))
                    .child("Positions use logical pixels, after scale and rotation."),
            );
        scroll_col = scroll_col.child(
            field_card("Position", Some(monitor.position_desc())).child(position_body),
        );

        // VRR
        let vrr_note = match &live {
            Some(output) if output.vrr_supported => {
                "Niri reports that this monitor supports variable refresh rate."
            }
            Some(_) => "Niri reports that this monitor does not support variable refresh rate.",
            None => "Connect the monitor in Niri to check variable refresh rate support.",
        };
        let vrr_body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(rgba(if matches!(&live, Some(o) if !o.vrr_supported) {
                        theme.yellow
                    } else {
                        theme.dim
                    }))
                    .child(vrr_note),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_1()
                    .child(chip(
                        "monitor-vrr-off",
                        "Off",
                        monitor.vrr == Vrr::Off,
                        true,
                        cx.listener(|this, _ev, _window, cx| {
                            this.editor_set_vrr(Vrr::Off, cx)
                        }),
                    ))
                    .child(chip(
                        "monitor-vrr-always",
                        "Always on",
                        monitor.vrr == Vrr::Always,
                        true,
                        cx.listener(|this, _ev, _window, cx| {
                            this.editor_set_vrr(Vrr::Always, cx)
                        }),
                    ))
                    .child(chip(
                        "monitor-vrr-demand",
                        "On demand",
                        monitor.vrr == Vrr::OnDemand,
                        true,
                        cx.listener(|this, _ev, _window, cx| {
                            this.editor_set_vrr(Vrr::OnDemand, cx)
                        }),
                    )),
            );
        scroll_col = scroll_col.child(
            field_card("Variable refresh rate", Some(monitor.vrr.desc().to_string()))
                .child(vrr_body),
        );

        // Backdrop color
        let swatch_color = parse_hex_rgba(&monitor.backdrop);
        let mut backdrop_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(text_field(editor.backdrop_input.clone())));
        if let Some(color) = swatch_color {
            backdrop_row = backdrop_row.child(
                div()
                    .size(px(24.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgba(theme.border_strong))
                    .bg(rgb(color)),
            );
        }
        backdrop_row = backdrop_row.child(
            button(
                "editor-backdrop-apply",
                "Use color",
                ButtonKind::Secondary,
                true,
                cx.listener(|this, _ev, _window, cx| this.editor_apply_backdrop(cx)),
            )
            .px(px(12.0))
            .py(px(6.0))
            .text_xs(),
        );
        let backdrop_body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().flex_row().gap_1().child(chip(
                    "monitor-backdrop-auto",
                    "Automatic",
                    monitor.backdrop.is_empty(),
                    true,
                    cx.listener(|this, _ev, _window, cx| this.editor_set_backdrop_auto(cx)),
                )),
            )
            .child(backdrop_row)
            .child(
                div()
                    .text_xs()
                    .text_color(rgba(theme.dim_faint))
                    .child("The backdrop color shows between workspaces and in the overview."),
            );
        scroll_col = scroll_col.child(
            field_card("Backdrop color", Some(monitor.backdrop_desc())).child(backdrop_body),
        );

        // Modeline
        let modeline_body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(rgba(theme.yellow))
                    .child("A modeline overrides the mode above. An out-of-spec modeline can damage the display."),
            )
            .child(
                div().flex().flex_row().gap_1().child(chip(
                    "monitor-modeline-none",
                    "None (use the mode above)",
                    monitor.modeline.is_empty(),
                    true,
                    cx.listener(|this, _ev, _window, cx| this.editor_set_modeline_none(cx)),
                )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(text_field(editor.modeline_input.clone())))
                    .child(
                        button(
                            "editor-modeline-apply",
                            "Use modeline",
                            ButtonKind::Secondary,
                            true,
                            cx.listener(|this, _ev, _window, cx| this.editor_apply_modeline(cx)),
                        )
                        .px(px(12.0))
                        .py(px(6.0))
                        .text_xs(),
                    ),
            );
        scroll_col = scroll_col.child(
            field_card("Modeline", Some(monitor.modeline_desc())).child(modeline_body),
        );

        // Remove monitor
        let remove_box = if editor.remove_confirm.as_deref() == Some(monitor.name.as_str()) {
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .p_3()
                .rounded_xl()
                .border_1()
                .border_color(rgba(theme.red_border))
                .bg(rgba(theme.red_bg))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgba(theme.red))
                        .child(format!("Remove {} from the greeter config?", monitor.name)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(button(
                            "monitor-remove-cancel",
                            "Cancel",
                            ButtonKind::Secondary,
                            true,
                            cx.listener(|this, _ev, _window, cx| {
                                this.editor_cancel_remove(cx)
                            }),
                        ))
                        .child(button(
                            "monitor-remove-confirm",
                            "Remove",
                            ButtonKind::Danger,
                            true,
                            cx.listener(|this, _ev, _window, cx| {
                                this.editor_confirm_remove(cx)
                            }),
                        )),
                )
        } else {
            div().w_full().flex().flex_row().justify_end().child(button(
                "monitor-remove",
                "Remove this monitor",
                ButtonKind::Danger,
                true,
                cx.listener(|this, _ev, _window, cx| this.editor_ask_remove(cx)),
            ))
        };
        scroll_col = scroll_col.child(remove_box);

        let editor_scroll = self.editor_scroll.clone();
        col.child(
            div()
                .id("monitor-editor-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&editor_scroll)
                .child(scroll_col),
        )
    }
}

fn parse_hex_rgba(color: &str) -> Option<u32> {
    let value = color.trim().strip_prefix('#')?;
    if value.len() != 6 {
        return None;
    }
    u32::from_str_radix(value, 16).ok()
}

fn format_elapsed(seconds: f32) -> String {
    let total = seconds.max(0.0) as u64;
    let minutes = total / 60;
    let secs = total % 60;
    format!("{minutes}:{secs:02}")
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let base = self.render_main(scale, cx);
        match self.screen {
            Screen::Main => base,
            Screen::Progress => base.child(overlay(self.render_progress(scale, cx))),
            Screen::CheckReport => base.child(overlay(self.render_check_report(scale, cx))),
            Screen::Monitors => base.child(overlay(self.render_monitors(scale, cx))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, Modifiers, WindowBounds, WindowOptions, point, size};

    async fn open_window(cx: &mut gpui::TestAppContext) -> (gpui::VisualTestContext, gpui::Entity<AppView>) {
        let window = cx
            .update(|cx| {
                // A tall test window keeps every utility row on screen.
                let bounds = Bounds::centered(None, size(px(900.0), px(1600.0)), cx);
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        ..Default::default()
                    },
                    |_w, cx| cx.new(|cx| AppView::new(cx)),
                )
            })
            .await
            .unwrap();
        let mut vcx = gpui::VisualTestContext::from_window(window.into(), cx);
        let view = window.root(&mut vcx).unwrap();
        vcx.run_until_parked();
        (vcx, view)
    }

    fn click_selector(vcx: &mut gpui::VisualTestContext, selector: &'static str) {
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing element {selector}"));
        let center = bounds.center();
        vcx.simulate_click(point(center.x, center.y), Modifiers::none());
        vcx.run_until_parked();
    }

    #[gpui::test]
    async fn clicking_a_utility_name_opens_the_popup_below(cx: &mut gpui::TestAppContext) {
        let (mut vcx, view) = open_window(cx).await;
        assert!(vcx.debug_bounds("utility-name-hostname").is_some());
        assert!(vcx.debug_bounds("utility-popup-hostname").is_none());
        click_selector(&mut vcx, "utility-name-hostname");
        let open = view.read_with(&vcx, |v, _| v.open_utility);
        assert_eq!(open, Some(Utility::Hostname));
        let name_bounds = vcx.debug_bounds("utility-name-hostname").unwrap();
        let popup_bounds = vcx.debug_bounds("utility-popup-hostname").unwrap();
        assert!(
            popup_bounds.top() >= name_bounds.bottom() - px(1.0),
            "popup must appear below the name (name bottom {:?}, popup top {:?})",
            name_bounds.bottom(),
            popup_bounds.top()
        );
        // Open another utility: only one popup at a time.
        click_selector(&mut vcx, "utility-name-fnmode");
        assert_eq!(view.read_with(&vcx, |v, _| v.open_utility), Some(Utility::FnMode));
        assert!(vcx.debug_bounds("utility-popup-hostname").is_none());
        assert!(vcx.debug_bounds("utility-popup-fnmode").is_some());
        // Clicking the same name closes the popup.
        click_selector(&mut vcx, "utility-name-fnmode");
        assert_eq!(view.read_with(&vcx, |v, _| v.open_utility), None);
        assert!(vcx.debug_bounds("utility-popup-fnmode").is_none());
    }

    #[gpui::test]
    async fn hostname_popup_validates_the_input(cx: &mut gpui::TestAppContext) {
        let (mut vcx, view) = open_window(cx).await;
        click_selector(&mut vcx, "utility-name-hostname");
        view.read_with(&vcx, |v, _| v.hostname_current.clone());
        let input = view.read_with(&vcx, |v, _| v.hostname_input.clone());
        vcx.update(|window, cx| {
            input.update(cx, |input, cx| input.set_text("bad name", cx));
            let _ = window;
        });
        click_selector(&mut vcx, "hostname-apply");
        let error = view.read_with(&vcx, |v, _| v.hostname_error.clone());
        assert!(error.is_some(), "invalid hostname must show an error");
        assert!(matches!(view.read_with(&vcx, |v, _| v.job_status), RunStatus::Idle));
    }

    #[gpui::test]
    async fn monitor_editor_opens_and_edits_config(cx: &mut gpui::TestAppContext) {
        let (mut vcx, view) = open_window(cx).await;
        // Provide data without touching the system: a saved config and one live output.
        vcx.update(|_window, app| {
            view.update(app, |v, cx| {
                let saved = "output \"DP-1\" {\n    mode \"2560x1440@144.000\"\n    scale 1\n    transform \"normal\"\n    position x=0 y=0\n}\n";
                v.greeter = GreeterData {
                    monitors: crate::monitors::parse_greeter_config(saved),
                    live: crate::monitors::parse_live_outputs(
                        r#"{"DP-1":{"make":"LG","model":"27GL850","modes":[{"width":2560,"height":1440,"refresh_rate":144000,"is_preferred":true}],"current_mode":0,"logical":{"x":0,"y":0,"scale":1,"transform":"Normal"},"vrr_supported":true}}"#,
                        "DP-1",
                    ),
                    original_text: saved.into(),
                    error: None,
                };
                v.greeter_loading = false;
                v.toggle_utility(Utility::GreeterMonitors, cx);
                v.open_monitor_editor(cx);
                cx.notify();
            });
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("monitors-editor").is_some());
        assert!(vcx.debug_bounds("monitor-item-0").is_some());
        // Change the transform to 90 degrees.
        let transform_btn = vcx.debug_bounds("monitors-editor").unwrap();
        assert!(transform_btn.size.width > px(0.0));
        vcx.update(|_window, app| {
            view.update(app, |v, cx| {
                v.editor_set_transform("90", cx);
                v.editor_set_vrr(Vrr::OnDemand, cx);
            });
        });
        let (transform, vrr) = view.read_with(&vcx, |v, _| {
            let m = &v.editor.as_ref().unwrap().monitors[0];
            (m.transform.clone(), m.vrr)
        });
        assert_eq!(transform, "90");
        assert_eq!(vrr, Vrr::OnDemand);
        // Preview renders the generated file.
        click_selector(&mut vcx, "monitors-preview");
        assert!(vcx.debug_bounds("monitor-preview").is_some());
        let content = view.read_with(&vcx, |v, _| {
            monitors::generate_config(&v.editor.as_ref().unwrap().monitors)
        });
        assert!(content.contains("    transform \"90\""));
        assert!(content.contains("    variable-refresh-rate on-demand=true"));
        // Close the editor without saving.
        click_selector(&mut vcx, "monitors-close");
        assert!(view.read_with(&vcx, |v, _| v.editor.is_none()));
        assert!(matches!(view.read_with(&vcx, |v, _| v.screen), Screen::Main));
    }

    #[gpui::test]
    async fn progress_popup_shows_errors_and_closes(cx: &mut gpui::TestAppContext) {
        let (mut vcx, view) = open_window(cx).await;
        vcx.update(|_window, app| {
            view.update(app, |v, cx| {
                v.job_status = RunStatus::Finished;
                v.job_kind = Some(JobKind::Utility(Utility::ProtonGe));
                v.job_title = "GE-Proton installer".into();
                v.job_subtitle = "Installing".into();
                v.job_success_message = "Installed.".into();
                v.job_code = Some(1);
                v.job_exit_error = Some("Could not download.".into());
                v.job_logs = vec!["▸ Checks".into(), "✗ Error: Could not download.".into()];
                v.screen = Screen::Progress;
                cx.notify();
            });
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("progress-card").is_some());
        click_selector(&mut vcx, "progress-details-toggle");
        assert!(vcx.debug_bounds("progress-log").is_some());
        click_selector(&mut vcx, "progress-close");
        assert!(matches!(view.read_with(&vcx, |v, _| v.screen), Screen::Main));
        let toast = view.read_with(&vcx, |v, _| v.toast.as_ref().map(|t| t.kind));
        assert_eq!(toast, Some(ToastKind::Error));
    }

    #[gpui::test]
    async fn discord_rpc_section_lets_the_user_pick_a_client(cx: &mut gpui::TestAppContext) {
        let (mut vcx, view) = open_window(cx).await;
        click_selector(&mut vcx, "utility-name-discord-rpc");
        vcx.update(|_window, app| {
            view.update(app, |v, cx| {
                v.main_scroll.scroll_to_bottom();
                cx.notify();
            });
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("rpc-client-org.equicord.equibop").is_some());
        assert!(vcx.debug_bounds("rpc-client-dev.vencord.Vesktop").is_some());
        click_selector(&mut vcx, "rpc-client-dev.vencord.Vesktop");
        let selected = view.read_with(&vcx, |v, _| v.rpc_selected.clone());
        assert_eq!(selected, Some("dev.vencord.Vesktop".into()));
        assert!(vcx.debug_bounds("rpc-apply").is_some());
    }

    #[gpui::test]
    async fn check_report_shows_all_items_and_actions(cx: &mut gpui::TestAppContext) {
        let (mut vcx, view) = open_window(cx).await;
        vcx.update(|_window, app| {
            view.update(app, |v, cx| {
                v.check_report = Some(CheckReport {
                    items: vec![
                        crate::sysutil::CheckItem {
                            status: CheckStatus::Pass,
                            title: "Secure Boot enabled".into(),
                            details: vec![],
                        },
                        crate::sysutil::CheckItem {
                            status: CheckStatus::Fail,
                            title: "Kernel lockdown integrity mode".into(),
                            details: vec!["Lockdown mode is disabled".into()],
                        },
                    ],
                    summary: "1 of 2 checks failed.".into(),
                    summary_ok: Some(false),
                    notes: vec!["Reboot to apply kernel arguments.".into()],
                    can_set_kargs: true,
                    error: None,
                });
                v.screen = Screen::CheckReport;
                cx.notify();
            });
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("check-card").is_some());
        click_selector(&mut vcx, "check-set");
        assert_eq!(
            view.read_with(&vcx, |v, _| v.check_confirm),
            Some(CheckAction::Set)
        );
        assert!(vcx.debug_bounds("check-confirm-ok").is_some());
        click_selector(&mut vcx, "check-confirm-cancel");
        assert_eq!(view.read_with(&vcx, |v, _| v.check_confirm), None);
        click_selector(&mut vcx, "check-close");
        assert!(matches!(view.read_with(&vcx, |v, _| v.screen), Screen::Main));
    }
}
