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
- **Discord RPC for Flatpak apps** — finds Flatpak Discord clients and live
  RPC sockets, lets you choose the client for Discord Rich Presence and links
  it to every Flatpak app. It supports Equibop, Vesktop, Discord and WebCord,
  plus other clients. See the guide below.

## Discord RPC for Flatpak apps

Flatpak apps run in a sandbox. Each app has its own runtime folder, so an app
like Sonora cannot see the Discord RPC socket of a Flatpak Discord client by
default.

The RPC client library looks for `discord-ipc-0` … `discord-ipc-9` inside
`$XDG_RUNTIME_DIR`. A Flatpak Discord client keeps its socket in its own
runtime folder instead:

| Flatpak version | Socket folder |
|:--|:--|
| 1.18 and newer | `/run/user/UID/.flatpak/<app-id>/xdg-run/` |
| older | `/run/user/UID/app/<app-id>/` |

The tool fixes this with two parts:

1. Symlinks `/run/user/UID/discord-ipc-0` … `discord-ipc-9` that point to the
   selected client's socket folder. The selected client writes its socket
   there when it starts, so the links stay valid.
2. A global user Flatpak override (`flatpak override --user`) that lets every
   Flatpak app see those links and the runtime folder of the selected client.

The four supported clients are:

| Client | Flatpak application ID |
|:--|:--|
| Equibop | `org.equicord.equibop` |
| Vesktop | `dev.vencord.Vesktop` |
| Discord | `com.discordapp.Discord` |
| WebCord | `io.github.spacingbat3.webcord` |

### What the tool does

Open **Discord RPC for Flatpak apps**. The tool searches:

- installed Flatpak apps in the system store (`/var/lib/flatpak/app`) and the
  user store (`~/.local/share/flatpak/app`);
- apps whose ID contains a Discord client word, such as `discord`, `vesktop`,
  `equibop`, `webcord`, `vencord` or `equicord`;
- live `discord-ipc-N` sockets in both Flatpak layouts, also for clients that
  are not in the supported list;
- a custom Flatpak application ID that you type in the field **Another Flatpak
  client**.

Each row shows the client name, its Flatpak application ID and a status:
`socket found`, `installed, not running` or `not installed`. Click a row to
choose the client, then click **Apply Discord RPC link**. The tool:

1. creates or retargets the `discord-ipc-0` … `discord-ipc-9` links in
   `/run/user/UID` (it does not replace a real socket or file that is not a
   link);
2. sets the global Flatpak override. The four supported clients are always
   exposed, so you can switch between them without waiting for another
   override. The custom client is added when selected and removed when you
   switch to another client;
3. installs the script
   `~/.local/share/alyss-utilities/discord-rpc-link.sh` and the systemd user
   service `~/.config/systemd/user/alyss-discord-rpc.service`, and enables the
   service. The service recreates the links at every login;
4. saves the selected client in
   `~/.config/alyss-utilities/discord-rpc.json`.

After you click **Apply Discord RPC link**, close and reopen the Flatpak apps
that should show their activity (for example Sonora). A running sandbox keeps
the permissions it had at startup. If the Discord client is not running yet,
start it; the links point to its socket path and work as soon as the socket
exists.

### Switch to another client

Open the tool again, choose the new client (for example Equibop after
Vesktop) and click **Apply Discord RPC link**. The tool retargets the links.
Restart the apps that use the RPC.

### Other (unsupported) clients

The tool finds a client when the app is installed and its ID contains a
client word, or when the client is running and has a live `discord-ipc-N`
socket in one of the two Flatpak layouts. For a client that is not in the
list, type its Flatpak application ID in **Another Flatpak client** and click
**Add client**, then choose it and apply. The client must create
`discord-ipc-0` (or another slot) inside its own runtime folder; that is the
standard Discord RPC socket name. If it uses a different socket name, add the
grant manually with `flatpak override --user --filesystem=...`.

### Manual commands

Show the global override:

```bash
flatpak override --user --show
```

Run the login script by hand:

```bash
~/.local/share/alyss-utilities/discord-rpc-link.sh
ls -l /run/user/$(id -u)/discord-ipc-*
```

Check the socket of the selected client (example for Equibop):

```bash
ls -l /run/user/$(id -u)/.flatpak/org.equicord.equibop/xdg-run/discord-ipc-*
```

### Troubleshooting

- **No activity in Discord**: make sure the Discord client is running, then
  restart the app that should show its activity. The Flatpak override only
  applies to apps started after it was set.
- **The link points to the wrong client**: choose the right client in the tool
  and apply again.
- **The link disappears after logout**: check the service with
  `systemctl --user status alyss-discord-rpc.service` and run
  `systemctl --user enable alyss-discord-rpc.service`.
- **A custom client is not found**: start the client once and click **Search
  again**. The tool lists running clients with a live socket.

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
| `src/discord_rpc.rs` | Discord RPC client search, Flatpak override, links and login persistence |
| `src/runner.rs` | Runs commands in a pseudo-terminal, streams output, handles prompts and cancel |
| `src/sysutil.rs` | Hostname rules, USB device list, anti-cheat report parser, system status |
| `src/text_input.rs` | Text input element |
| `src/theme.rs`, `src/ui.rs` | Mandara theme colors and shared widgets |
| `src/assets.rs` | Embedded icon and high-quality icon scaling |
| `assets/icon.png` | Alyss icon |
