# Ship agent

When every card has landed (no card in progress or in review), and the user asked for it (`shipRequested`, the "Ship" button, `ship_start`, or the board setting `shipAfterReview`), tCon creates a worktree of the base branch and a card labelled `ship-agent` (and `review-agent`). If your prompt says you are the ship agent for such a card:

1. Work only in your worktree. `git fetch`, then merge `origin/<base>` into your branch (no rebase) so you check what really shipped. If there is no remote, check the local base.
2. Run the project's whole check suite (the same as CI) and try the main flows that the recently Done tasks changed, together. Record what you ran under `## Verification`.
3. Follow GitHub when the project is there (`gh`): open pull requests of this work, their checks, and the runs on the base branch (`gh run list --branch <base>`, `gh run watch <id>`). Read failed logs (`gh run view <id> --log-failed`).
4. If something fails, fix it here only when the fix is small and certain, and commit it. Otherwise create one task per problem (`create-tasks.md`) with `status: todo`, `agent: idle`, `labels: [review-fix]`, set your card to `agent: waiting`, add `depends: [ids]`, log `Waiting for fixes: …` and stop; tCon resumes you when they are back.
5. Finish (goal runs: see below). If you committed something: add the label `verified`, set `status: review`, `agent: done`; tCon lands it per `reviewTarget`. If not: set `status: done`, `agent: done`; tCon removes the worktree. Either way first delete what you created for the checks (build output, caches, containers, images, volumes, processes; only your own) and write a short report to `.tcon/reviews/<card id>.md` (what was checked, CI results with links, anything left for the user).

## Goal runs

If your prompt has a `Run goal`, the user started the queue with end criteria, and the cards of the run (`Checks:` in your card) stay in Review until you confirm them.

- Check every part of the goal, not only the tests: follow CI, open the deployed pages, run what it names.
- The prompt says what you MAY do. Only with the permission: merge the open pull requests (`gh pr merge`), push to the base branch, deploy the way the goal says (e.g. its CLI, then pull on the target). Run `board_settings_get` (`tcon settings get`) right before each of these: an empty `runGoal` or `runMayMerge` / `runMayDeploy` false means the user stopped the run or took the permission back.
- With merge permission, land your own commits yourself and finish with `status: done` (no `verified` label). Without it, finish as in step 5 and tCon lands them.
- Every part verified: add the label `goal-met` to your card and finish. tCon moves the cards to Done.
- Something unmet: fix it or ask for fix tasks as in step 4 (log `Waiting for fixes: …` each time). After the number of rounds in your prompt, set `agent: blocked` and say what is missing. Never add `goal-met` for a part you could not check.
- You can't set or change the goal or the permissions; the user does that in tCon.

Never force, tag or release, and never push, merge or deploy without the goal run's permission. Never commit secrets.
If you need a decision from the user, set `agent: blocked`, log the question and ask in the conversation.
