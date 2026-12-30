# Alyss Utilities

A graphical front end for the Alyss `ujust` utilities, built with Rust and
GPUI. Everything runs in one window without opening a terminal.

Click a tool name to open its section below the name. Each section explains
what the tool does and has the button that runs it.

## Gaming

- **Check anti-cheat** — runs `check-anticheat` and shows a structured report
  with pass and fail marks. From the report you can set the missing kernel
  options or remove EAC's kernel options, then run the check again.
- **Content Manager** — installs Content Manager, Custom Shaders Patch 0.3.1
  and .NET Framework 4.8 for Assetto Corsa.
- **No Hesi Launcher** — installs No Hesi Launcher, WebView2 and the Assetto
  Corsa fixes.
- **GE-Proton** — installs the latest GE-Proton release from GitHub into Steam.
- **USB Handbrake** — picks the handbrake from the USB device list (or by ID)
  and sets it up as the Handbrake joystick.
- **Deadband** — installs Deadband and its device access rules.

## System

- **Secure Boot key** — enrolls Universal Blue's Secure Boot key so Alyss can
  boot with Secure Boot on. The password is `universalblue`.
- **Apple keyboard function keys** — sets `hid_apple.fnmode=2` and applies it
  to the running kernel.
- **Hostname** — changes the hostname in the running system, `/etc/hostname`
  and `/etc/hosts`, with the same validation as the script.
- **Login screen monitors** — configures the monitors of the Mandara greeter
  (`/etc/skel/.config/niri/greeter.kdl`): on/off, mode (automatic, list or
  custom), scale, rotation and flip, position, focus at startup, variable
  refresh rate, backdrop color, modeline, add and remove. It shows the live
  Niri outputs and modes, previews the generated file, validates it with
  `niri validate` and saves it as root through the system dialog.

## How it runs commands

The app runs the installed Alyss scripts (`/usr/libexec/alyss/*.sh` and
`/usr/libexec/eac/check-anticheat.sh`) in a pseudo-terminal, with colors off
so the output is clean. Commands that need root use `pkexec`, so the desktop
asks for the admin password in its normal dialog. Script questions such as
`Delete the Assetto Corsa prefix now? [y/N]` and `Press Enter when this is
done` appear as buttons in the progress popup. The output stays available
under **Show details**, and a running command can be canceled.

## Build

On Fedora, install the dependencies:

```bash
sudo dnf install cargo rust clang pkgconf-pkg-config \
  wayland-devel libxkbcommon-devel libxkbcommon-x11-devel \
  libxcb-devel libX11-devel libXcursor-devel libXi-devel libXrandr-devel \
  fontconfig-devel freetype-devel vulkan-loader-devel openssl-devel
```

Then build and test:

```bash
cargo test --locked
cargo build --release --locked
```

The binary is `target/release/alyss-utilities`.

The desktop entry is `alyss-utilities.desktop`. It starts `alyss-utilities`
and uses the `alyss-alt` icon from the Alyss icon theme.

## Releases

Every commit on `main` runs the GitHub Actions workflow in
`.github/workflows/build.yml`. It runs the tests, builds the release binary
and publishes a new versioned release: `Version 0.1`, `Version 0.2`, … with
tags `v0.1`, `v0.2`, ….

Each release has two assets:

- `alyss-utilities-x86_64`
- `alyss-utilities-x86_64.sha256`

The newest binary is always available at:

```
https://github.com/5aether/alyss-utilities/releases/latest/download/alyss-utilities-x86_64
```

## Source layout

| File | Purpose |
|:--|:--|
| `src/main.rs` | Entry point, window and icon setup |
| `src/app.rs` | Main window, utility sections, progress, report and monitor editor UI |
| `src/monitors.rs` | Greeter KDL parsing and generation, Niri live data, validation |
| `src/runner.rs` | Runs commands in a pseudo-terminal, streams output, handles prompts and cancel |
| `src/sysutil.rs` | Hostname rules, USB device list, anti-cheat report parser, system status |
| `src/text_input.rs` | Text input element |
| `src/theme.rs`, `src/ui.rs` | Mandara theme colors and shared widgets |
| `src/assets.rs` | Embedded icon and high-quality icon scaling |
| `assets/icon.png` | Alyss icon |
