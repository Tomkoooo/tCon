# Claude sessions and accounts

**What you'll get:** clear session status, several Claude accounts that you switch with one click, and automatic switching when a limit is hit.

## Session status

Claude Code writes a status escape sequence (OSC 7501) to its terminal. tCon reads it and strips it. No plugin or API key is needed.

| State | Meaning |
| --- | --- |
| Working | Claude is busy |
| Needs you | Claude waits for an answer or a permission |
| Done | The turn finished |
| Error | The session failed |

The state shows on the tab, in the status bar and on the Dock badge. If a session needs you, finishes or fails out of view, tCon sends a
notification. Click it to jump to its project and terminal (or the task card, if that terminal is closed).
Choose which events notify in **Settings → Notifications**.

Press **⌘J** to go to a session that needs you first, then to unseen done or error ones.

## Models

Set the default model in **Settings → Claude**. Override it per project in **Project Settings**. You can use Opus, Sonnet, Haiku or any model ID.

`Opus`, `Sonnet` and `Haiku` are aliases, so they follow the newest model of each family. tCon doesn't
set the effort level of a session: choose it in Claude Code with `/effort`.

## Model routing

To use fewer tokens, tCon gives Claude a short set of rules and four agents:

| Work | Who does it |
| --- | --- |
| Broad searches, browsing many files | `tcon-scout` and `Explore` agents (Haiku) |
| Renames and other exact, mechanical edits | `tcon-clerk` agent (Haiku) |
| Small and normal work | the session itself, on its model |
| Hard debugging, design, large refactors | `tcon-heavy` agent (Opus, `xhigh` effort), only after Claude asks and you say yes |

Agents get short prompts that point to files and put long results into a file. The session's own
model never changes (only `/model` does that), and routing is an instruction Claude follows, not a
guarantee.

It is on by default. tCon installs the agents and the `tcon-router` skill into `~/.claude` and links
them into your other accounts; new sessions that tCon starts also get the rules. Turn it off under
**Settings → Claude → Model routing** (`claude.modelRouter`) and tCon removes its files. It never
overwrites a file of yours: if you already have an `Explore.md` agent, yours stays. Unattended agents
never ask about Opus.

## Role agents

Turn on **Settings → Claude → Role agents** (`claude.eccAgents`, off by default) to install eight
specialists, adapted from [ECC](https://github.com/affaan-m/ECC) v2.2.3 (MIT), as `tcon-ecc-<name>` agents:

| Card role | Agent | Model |
| --- | --- | --- |
| Planner | `tcon-ecc-planner` | Opus |
| Architect | `tcon-ecc-architect` | Opus |
| Security | `tcon-ecc-security-reviewer` | Opus |
| Code review | `tcon-ecc-code-reviewer` | Sonnet |
| Test first | `tcon-ecc-tdd-guide` | Sonnet |
| Build errors | `tcon-ecc-build-error-resolver` | Sonnet |
| End-to-end tests | `tcon-ecc-e2e-runner` | Sonnet |
| Docs | `tcon-ecc-doc-updater` | Haiku |

Give a card a **Role** in its drawer (or `tcon tasks update T-12 --role security`): the agent working it
is told to hand that part to the matching specialist. With the agents installed, triage can set roles
and the review agent asks the code and security reviewers. Turning the setting off removes only tCon's
files. On a host, set it in the host's `~/.tcon/settings.json` and restart `tcon-host`. Each specialist
starts with an empty context, so expect more tokens, not fewer.

## Code graph

A new session often reads through a lot of a project before it starts working. With a code graph,
Claude can look up where things are instead. It is **off by default** and switched on per project:
**Project Settings → Code graph**, then **Install graphify** if it isn't there yet. tCon installs the
pinned [graphify](https://github.com/Graphify-Labs/graphify) release into `~/.tcon/graphify/venv`
(Python 3.11.5 to 3.14 needed), and never without that click.

- The graph is built on your machine from the code alone: no LLM, nothing is sent anywhere.
- It lives in the project's `graphify-out/`, which tCon adds to `.git/info/exclude`. Worktrees use the
  main checkout's graph. It refreshes in the background when a Claude session starts.
- New sessions that tCon starts are told to look code up in the graph first, and to read the code
  themselves when the answer is unclear or not enough. They get the `tcon-graphify` skill.
- Switching it off removes the folder tCon created. A committed `graphify-out/` is used as it is.

The saving depends on the project and the question, so compare: the same setting shows the average
tokens read per session with and without the graph (counted from Claude's own transcripts, for
sessions tCon started after you first switched the project). Different tasks cost different amounts,
so look at many sessions. From a terminal: `tcon graphify status | on | off | build`.

## Accounts

1. Open **Settings → Accounts → Add account**. The login runs in a terminal of the current project.
2. Switch with the account chip in the tab bar. New sessions use the account. tCon offers to restart idle ones.
3. Pin a project to one account in **Project Settings**.

Each account has its own `CLAUDE_CONFIG_DIR` under `~/.claude-accounts/`. The default account uses `~/.claude`.
Settings, `CLAUDE.md`, commands, agents, skills, plugins and project history are shared. Only the login is separate.

To give one project's run queue and agents their own account, use **Claude account** in the
[run queue](run-queue.md#tie-a-queue-to-one-account).

## Several accounts on a host

A `tcon-host` server has its own logins. Add a second one in a terminal on the server:

```sh
CLAUDE_CONFIG_DIR=~/.claude-b claude auth login
```

and list it in `~/.tcon/settings.json`:

```json
{ "agents.accounts": ["~/.claude-b"] }
```

Then, in a project folder, `tcon queue account .claude-b` ties that board's agents to it. The phone app has no account picker yet.

## Usage and limits

The account chip and **Settings → Accounts** show the 5-hour and weekly usage Claude Code last printed, and when a hit limit resets.

To switch automatically when an account hits its limit, use **Account chip → Auto-Switch on Usage Limit**. For agents only,
use the board's run queue: see [Run queue and usage reserve](run-queue.md).

With two or more accounts, a moved session continues without Claude Code's "This session belongs to another account"
question. The conversation so far is then sent under the new account, also when that account is in another organization.

## The `tcon` command

Install it in **Settings → Claude integration**. It reaches the open app through a local socket, which repairs
itself if it stops answering. The same page shows the socket's state and has **Restart socket**; `tcon doctor`
checks it from a terminal. Only one running tCon serves the socket.

## Credentials

tCon does not store Claude credentials. **Settings → Security** audits where each account's login lives and can fix loose file permissions.
Read [SECURITY.md](../../SECURITY.md) for the threat model.
