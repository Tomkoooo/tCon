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
notification. Choose which events notify in **Settings → Notifications**.

Press **⌘J** to go to a session that needs you first, then to unseen done or error ones.

## Models

Set the default model in **Settings → Claude**. Override it per project in **Project Settings**. You can use Opus, Sonnet, Haiku or any model ID.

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

## Credentials

tCon does not store Claude credentials. **Settings → Security** audits where each account's login lives and can fix loose file permissions.
Read [SECURITY.md](../../SECURITY.md) for the threat model.
