---
name: tcon-router
description: Model routing that saves tokens. Use when deciding whether to hand work to a subagent, which model should do it, how agents pass results to each other, or when the user asks about tCon's Haiku / Sonnet / Opus routing.
---

<!-- tcon-router: {{version}} (installed by tCon and updated by it; delete this line to keep your own copy) -->

# Model routing

Read `rules.md` next to this file and follow it. tCon also adds it to every Claude session it starts.

The agents are in the `agents` folder of the Claude config dir: `tcon-scout` and `Explore` (Haiku,
search and browse), `tcon-clerk` (Haiku, mechanical edits), `tcon-heavy` (Opus, hard work).
Turn the whole thing off in tCon under Settings → Claude → Model routing.
