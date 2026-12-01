# tCon documentation

Pick the guide that fits what you want to do. Every page starts with what you will get and covers one task.

## Use tCon

| Page | You will |
| --- | --- |
| [Getting started](guide/getting-started.md) | Install tCon, open a project and run Claude |
| [Projects and terminals](guide/projects-and-terminals.md) | Work with tabs, splits and the panel |
| [Claude sessions and accounts](guide/claude-and-accounts.md) | Read session status, add accounts, handle limits |
| [Tasks and agents](guide/tasks-and-agents.md) | Capture tasks and let Claude work on them |
| [Run queue and usage reserve](guide/run-queue.md) | Run several agents without hitting limits |
| [Git](guide/git.md) | Stage, commit, branch and read the graph |
| [Browser](guide/browser.md) | Open dev servers and use tCon Chrome |
| [Settings and themes](guide/settings-and-themes.md) | Change themes, fonts, icons and config files |
| [Keyboard shortcuts](guide/shortcuts.md) | Find and change shortcuts |

## Run tCon on a server and use it from your phone

| Page | You will |
| --- | --- |
| [Phone app](phone.md) | Install the web app, sign in and use it every day |
| [Self-hosting overview](self-hosting/README.md) | Understand what runs where |
| [Tailscale setup](self-hosting/tailscale.md) | Set up the tailnet, tag and access rules |
| [Deploy with Docker Compose or Portainer](self-hosting/deploy.md) | Start the devbox container |
| [Update](self-hosting/updating.md) | Move to a new version |
| [Back up](self-hosting/backups.md) | Save the volumes and your boards |
| [Security checklist](self-hosting/security-checklist.md) | Check the setup before you rely on it |

## How it works

| Page | Topic |
| --- | --- |
| [Overview](architecture/overview.md) | Crates, folders and layer rules |
| [Agents](architecture/agents.md) | Agent states, who writes which field |
| [Remote access](architecture/remote.md) | The headless host and the phone app |
| [Security model](architecture/security.md) | What protects the host and what does not |
| [Host HTTP API](host-api.md) | Endpoints of `tcon-host` |
| [Agent interface](agent-interface.md) | The `tcon` command, MCP server and tool registry |

## Contribute

| Page | You will |
| --- | --- |
| [Development setup](contributing/setup.md) | Build and run tCon on macOS, Linux or Windows |
| [Checks](contributing/checks.md) | Run what CI runs |
| [Releases](contributing/releases.md) | Bump versions and publish |

## Design notes and prototypes

| Page | Topic |
| --- | --- |
| [Glossary](guide/glossary.md) | Terms used across the docs |
| [Remote architecture](remote-architecture.md) | Early design of the command surface and transports |
| [Remote security](remote-security.md) | Pairing and scope prototype |
| [Remote workspace](remote-client.md) | Open a project that lives on another tCon |
| [Remote connectivity](remote-connectivity.md) | WebRTC NAT probe and relay prototype |
| [Tailscale access](remote-tailscale.md) | Reaching a host over a tailnet |
| [Remote clients](remote-clients.md) | PWA or store apps: recommendation and mobile-shell spike |
| [Relay hosting](relay-hosting.md) | Running a relay |
| [Sync](sync.md) | Encrypted settings and project sync |

The in-app Help (**F1**) links to these pages. `npm run check:docs` keeps both in sync.
