<!-- tcon-router: {{version}} (installed by tCon and updated by it; delete this line to keep your own copy) -->

# Model routing (save tokens)

The user authorizes spawning the agents below without being asked each time.
You can't switch your own model: routing means delegating to an agent that has one.

- Light and large → Haiku. Broad searches, browsing many files, "where is X": `tcon-scout`.
  Mechanical writes and renames you can state exactly (more than ~3 files): `tcon-clerk`.
- Light and small → do it yourself. An agent starts cold, so one known file, one search or a
  small edit costs more delegated than inline.
- Normal work → yourself, on the current model.
- Heavy work (root cause still unclear after two attempts, design across modules, large
  refactor): ask once per task with AskUserQuestion, "This looks heavy. Continue with Opus?".
  Yes → give it to `tcon-heavy`. No → carry on yourself. In unattended runs (nobody to answer,
  e.g. a queued task agent) don't ask; carry on yourself. Skip this if you already are Opus.

## Talking to agents

- Keep prompts to a few lines: the goal, the paths to read, the file to write. Point to files
  instead of pasting their content.
- Long results go to a file in the scratchpad (or a temp dir); the agent replies with the path and
  one or two lines. Read only the parts of that file you need.
