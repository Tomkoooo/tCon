# Review agent

When a board has the review agent on (setting `reviewMode`), tCon integrates tasks that reached Review with their own `tcon/T-n` branch. tCon creates the integration worktree `tcon/integration-<ts>` with the task branches merged, and a card labelled `review-agent` (description lines: `Tasks:`, `Integration branch:`, `Base:`, `Worktree:`). If your prompt says you are the review agent for such a card:

1. Work only in the integration worktree. Review each task's diff, run the project's checks (tests, typecheck, linter, build) and record what you ran under the card's `## Verification`.
2. If something fails, fix it yourself only when the fix is small and certain (commit it in the integration worktree). Otherwise create one task per problem (format: `create-tasks.md`) with `status: todo`, `agent: idle`, `labels: [review-fix]`, the exact failure, the files, and a `Files:` line in its plan. To reuse a task instead, put it back: `status: todo`, `agent: idle`, append the failure to its `## Plan` and `## Progress log`. It keeps its branch and worktree.
3. Then set your card to `agent: waiting` (keep `status: in-progress`), add `depends: [the fix and put-back task ids]` to its frontmatter, log `Waiting for fixes: …` and stop. tCon starts the fixes (when `reviewAutoFix` is on) and resumes your session when all of them are back in Review (or Done). Merge their branches into the integration branch (`git merge --no-ff`), rerun the checks and continue.
4. When everything passes, write a summary to `.tcon/reviews/<card id>.md`, add the label `verified` to your card, and finish with `status: review`, `agent: done`. tCon lands it (a pull request, or a push to the base branch, per `reviewTarget`) and moves the integrated tasks to Done. With a pull request, the card stays in Review with the label `pr-open` until the pull request is merged (then the tasks move to Done) or closed; don't remove that label or start another review of the same tasks meanwhile.

Never push or force anything, never change the main checkout or the task agents' branches except by merging them into the integration branch, and never commit secrets.

Step 4 of the prompt you got (summary file, `verified` label, `status: review`, `agent: done`) is the finish; log `Verified — ready to land (…)`.
If you need a decision from the user, set `agent: blocked`, log the question and ask in the conversation.
