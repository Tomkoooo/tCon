# Development setup

**What you'll get:** tCon running from source on your machine.

## Requirements

- [Node.js](https://nodejs.org/) 22
- [Rust](https://rustup.rs/) stable
- `git`
- The [Tauri 2 system dependencies](https://tauri.app/start/prerequisites/) for your OS
- [Claude Code](https://docs.claude.com/en/docs/claude-code) to try the agents

### macOS

Install the Xcode command line tools: `xcode-select --install`.

### Linux

```sh
sudo apt-get install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libgtk-3-dev libssl-dev
```

The global shortcut and tray icon need X11. Wayland blocks global shortcuts. The headless crates (`tcon-core`, `tcon-host`) need none of these libraries.
The host's tests need `tmux`.

### Windows

Windows builds are not supported yet: the PTY shell setup and PATH lookup are Unix-only. Use WSL 2 with the Linux steps if you want to work on the shared code.

## Run

```sh
git clone https://github.com/Tomkoooo/tCon.git
cd tCon
npm install
npm run tauri dev
```

Other entry points:

| Command | What it does |
| --- | --- |
| `npm run dev:pwa` | The phone app with Vite. It proxies `/api` to a local `tcon-host` |
| `cargo run -p tcon-host -- serve --work <folder>` | The headless host on `127.0.0.1:8787` |
| `npm run build:pwa` | Build the phone app into `dist-pwa/` |

## Where things are

See the [architecture overview](../architecture/overview.md). The rules AI agents follow in this repository are in [CLAUDE.md](../../CLAUDE.md); `AGENTS.md` links to it.

Next: [Checks](checks.md).
