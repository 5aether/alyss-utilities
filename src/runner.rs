use std::os::fd::{FromRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::sysutil::{accent_rgb, which};

/// Shared state of the running job: cancel flag, process group and pty.
pub(crate) struct RunControl {
    pub(crate) cancel: AtomicBool,
    pgid: Mutex<Option<i32>>,
    master: Mutex<Option<RawFd>>,
}

impl RunControl {
    pub(crate) fn new() -> Self {
        Self {
            cancel: AtomicBool::new(false),
            pgid: Mutex::new(None),
            master: Mutex::new(None),
        }
    }

    pub(crate) fn reset(&self) {
        self.cancel.store(false, Ordering::SeqCst);
        *self.pgid.lock().unwrap() = None;
        *self.master.lock().unwrap() = None;
    }

    /// Stop the running command now. Used when the window closes.
    pub(crate) fn terminate(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(pid) = *self.pgid.lock().unwrap() {
            kill_group(pid, libc::SIGKILL);
        }
    }

    /// Send text to the standard input of the running command.
    pub(crate) fn send_input(&self, text: &str) {
        let fd = *self.master.lock().unwrap();
        let Some(fd) = fd else { return };
        let bytes = text.as_bytes();
        let mut written = 0;
        while written < bytes.len() {
            let n = unsafe {
                libc::write(
                    fd,
                    bytes[written..].as_ptr() as *const libc::c_void,
                    bytes.len() - written,
                )
            };
            if n <= 0 {
                break;
            }
            written += n as usize;
        }
    }
}

impl Drop for RunControl {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(pid) = *self.pgid.lock().unwrap() {
            kill_group(pid, libc::SIGKILL);
        }
        if let Some(fd) = self.master.lock().unwrap().take() {
            unsafe { libc::close(fd) };
        }
    }
}

pub(crate) fn kill_group(pid: i32, signal: i32) {
    unsafe {
        libc::kill(-pid, signal);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct JobPlan {
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) success_message: String,
    pub(crate) argv: Vec<String>,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) root: bool,
    pub(crate) initial_input: Option<String>,
    /// When true the GUI shows script prompts (`...? [y/N]`, `Press Enter...`)
    /// as buttons in the progress popup.
    pub(crate) smart_prompts: bool,
}

impl JobPlan {
    pub(crate) fn new(title: &str, subtitle: &str, success_message: &str, argv: Vec<String>) -> Self {
        Self {
            title: title.to_string(),
            subtitle: subtitle.to_string(),
            success_message: success_message.to_string(),
            argv,
            env: Vec::new(),
            root: false,
            initial_input: None,
            smart_prompts: false,
        }
    }
}

#[derive(Debug)]
pub(crate) enum RunEvent {
    Line {
        text: String,
        replace: bool,
    },
    Exit {
        code: Option<i32>,
        cancelled: bool,
        error: Option<String>,
    },
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            while let Some(&next) = chars.peek() {
                chars.next();
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn clean_text(bytes: &[u8]) -> String {
    let raw = String::from_utf8_lossy(bytes);
    strip_ansi(&raw)
        .trim_end_matches(['\r', ' '])
        .trim_end()
        .to_string()
}

/// Build the final argv. Root commands go through pkexec (the graphical
/// polkit agent asks for the password), never through a terminal window.
fn root_argv(argv: &[String], env: &[(String, String)]) -> Vec<String> {
    if unsafe { libc::geteuid() } == 0 {
        return argv.to_vec();
    }
    let mut out = Vec::new();
    if which("pkexec").is_some() {
        out.push("pkexec".to_string());
    } else {
        out.push("sudo".to_string());
        out.push("-n".to_string());
    }
    out.push("env".to_string());
    out.push("ALYSS_COLOR=0".to_string());
    out.push("NO_COLOR=1".to_string());
    out.push(format!("ALYSS_ACCENT={}", accent_rgb()));
    for (key, value) in env {
        out.push(format!("{key}={value}"));
    }
    out.extend(argv.iter().cloned());
    out
}

fn open_pty() -> Result<(RawFd, RawFd), String> {
    let mut master: libc::c_int = 0;
    let mut slave: libc::c_int = 0;
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(format!(
            "Could not create a pseudo-terminal: {}",
            std::io::Error::last_os_error()
        ));
    }
    unsafe {
        // The scripts ask questions on stdin. Turn echo off so the answers we
        // write do not show up again in the captured output.
        let mut term: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(slave, &mut term) == 0 {
            term.c_lflag &= !libc::ECHO;
            libc::tcsetattr(slave, libc::TCSANOW, &term);
        }
        let size = libc::winsize {
            ws_row: 50,
            ws_col: 160,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        libc::ioctl(master, libc::TIOCSWINSZ, &size);
    }
    Ok((master, slave))
}

fn read_output(master: RawFd, stop: Arc<AtomicBool>, tx: Sender<RunEvent>) {
    let mut pending: Vec<u8> = Vec::new();
    let mut visible = false;
    let mut buf = [0u8; 4096];

    let send_line = |text: String, replace: bool, tx: &Sender<RunEvent>| {
        let _ = tx.send(RunEvent::Line { text, replace });
    };

    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let mut pfd = libc::pollfd {
            fd: master,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pfd, 1, 80) };
        if ready > 0 {
            if pfd.revents & (libc::POLLIN | libc::POLLHUP) != 0 {
                let n = unsafe {
                    libc::read(master, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
                };
                if n <= 0 {
                    break;
                }
                let mut start = 0usize;
                for i in 0..n as usize {
                    match buf[i] {
                        b'\n' => {
                            pending.extend_from_slice(&buf[start..i]);
                            start = i + 1;
                            let text = clean_text(&pending);
                            pending.clear();
                            if text.is_empty() {
                                if !visible {
                                    send_line(String::new(), false, &tx);
                                }
                            } else {
                                send_line(text, visible, &tx);
                            }
                            visible = false;
                        }
                        b'\r' => {
                            pending.extend_from_slice(&buf[start..i]);
                            start = i + 1;
                            let text = clean_text(&pending);
                            pending.clear();
                            if !text.is_empty() {
                                send_line(text, visible, &tx);
                                visible = true;
                            }
                        }
                        _ => {}
                    }
                }
                pending.extend_from_slice(&buf[start..n as usize]);
            } else if pfd.revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
                break;
            }
        } else if ready == 0 {
            // Nothing new for a moment: show a line that has no newline yet
            // (the scripts print questions without a newline).
            if !pending.is_empty() {
                let text = clean_text(&pending);
                pending.clear();
                if !text.is_empty() {
                    send_line(text, visible, &tx);
                    visible = true;
                }
            }
        } else {
            break;
        }
    }
    if !pending.is_empty() {
        let text = clean_text(&pending);
        if !text.is_empty() {
            send_line(text, visible, &tx);
        }
    }
}

/// Run one plan in the calling thread. Output lines and the final exit event
/// are sent on `tx`.
pub(crate) fn run_job(plan: JobPlan, ctrl: Arc<RunControl>, tx: Sender<RunEvent>) {
    let argv = if plan.root {
        root_argv(&plan.argv, &plan.env)
    } else {
        plan.argv.clone()
    };
    if argv.is_empty() {
        let _ = tx.send(RunEvent::Exit {
            code: None,
            cancelled: false,
            error: Some("No command to run.".into()),
        });
        return;
    }

    let (master, slave) = match open_pty() {
        Ok(pair) => pair,
        Err(err) => {
            let _ = tx.send(RunEvent::Exit {
                code: None,
                cancelled: false,
                error: Some(err),
            });
            return;
        }
    };

    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .env("ALYSS_COLOR", "0")
        .env("NO_COLOR", "1")
        .stdin(unsafe { Stdio::from_raw_fd(libc::dup(slave)) })
        .stdout(unsafe { Stdio::from_raw_fd(libc::dup(slave)) })
        .stderr(unsafe { Stdio::from_raw_fd(libc::dup(slave)) });
    for (key, value) in &plan.env {
        cmd.env(key, value);
    }
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let _ = libc::ioctl(0, libc::TIOCSCTTY as libc::c_ulong, 0);
            Ok(())
        });
    }

    let mut child = match cmd.spawn() {
        Ok(child) => {
            drop(cmd);
            child
        }
        Err(err) => {
            unsafe {
                libc::close(master);
                libc::close(slave);
            }
            let _ = tx.send(RunEvent::Exit {
                code: None,
                cancelled: false,
                error: Some(format!("Could not start {}: {err}", argv[0])),
            });
            return;
        }
    };
    unsafe { libc::close(slave) };

    let pid = child.id() as i32;
    *ctrl.pgid.lock().unwrap() = Some(pid);
    *ctrl.master.lock().unwrap() = Some(master);

    if let Some(input) = plan.initial_input.as_deref() {
        ctrl.send_input(input);
    }

    let stop = Arc::new(AtomicBool::new(false));
    let reader_stop = stop.clone();
    let reader_tx = tx.clone();
    let reader = thread::spawn(move || read_output(master, reader_stop, reader_tx));

    let mut cancelled = false;
    let mut code: Option<i32> = None;
    let mut killed_at: Option<std::time::Instant> = None;

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                code = status.code();
                break;
            }
            Ok(None) => {}
            Err(_) => break,
        }
        if ctrl.cancel.load(Ordering::SeqCst) && !cancelled {
            cancelled = true;
            kill_group(pid, libc::SIGTERM);
            killed_at = Some(std::time::Instant::now());
        }
        if let Some(when) = killed_at {
            if when.elapsed() > Duration::from_millis(600) {
                kill_group(pid, libc::SIGKILL);
                killed_at = None;
            }
        }
        thread::sleep(Duration::from_millis(30));
    }

    // Wait for the last output lines, then release the pty.
    stop.store(true, Ordering::SeqCst);
    let _ = reader.join();
    if let Some(fd) = ctrl.master.lock().unwrap().take() {
        unsafe { libc::close(fd) };
    }
    *ctrl.pgid.lock().unwrap() = None;

    let _ = tx.send(RunEvent::Exit {
        code,
        cancelled,
        error: None,
    });
}


