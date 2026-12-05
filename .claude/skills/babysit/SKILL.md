---
name: babysit
description: Use when the user asks to merge a PR or get a PR merged ("merge this PR", "merge it", "get this merged", "land this"), or to babysit / watch / shepherd an open PR. Fixes merge conflicts and failing CI, handles the straightforward review comments, drives the PR to a mergeable state, then merges only after explicit user confirmation.
---

# Babysit a PR

A loop over the `gh` CLI, paced by the `loop` skill, that takes an open PR to a mergeable state. When the user asked for a merge, it ends with the merge, after confirmation.

## When to use

- The user asks to merge a PR or to get it merged.
- There is an open PR and the user explicitly wants it kept green.
- The user invokes `/babysit` directly.

Do NOT use when:

- A PR was just opened and nobody asked for a merge or a watch. `create-pr-with-review` ends once its review is presented.
- You are a subagent that opened a PR. Return to the parent and let the parent decide.

## Steps

### 1. Fetch PR state

Resolve the PR from the number or URL the user gave, otherwise from the current branch. If the branch has no PR, stop and say so.

```bash
gh pr view <number> --json number,title,state,isDraft,mergeable,reviewDecision,statusCheckRollup,mergeStateStatus,comments,reviews
```

### 2. Triage, in priority order

1. **Merge conflicts** (`mergeStateStatus == DIRTY`): run the `fix-merge-conflicts` skill, then push the resolution. Force-push only if the branch is yours and not shared.
2. **Failing checks** (`statusCheckRollup` entries with `conclusion: FAILURE`): run the `fix-ci` skill. Root-cause the failure, fix the underlying code or test, commit, push.
3. **Review comments**: read them, then act only on feedback you actually agree with.

   ```bash
   gh pr view <number> --json reviews,comments
   gh api "repos/{owner}/{repo}/pulls/<number>/comments" --paginate
   ```

   When a comment has a single mechanical answer (a rename, a guard clause, a formatting nit), make the edit and quote the comment in the commit message. When it hinges on a judgement call, or you can't tell what's being asked, don't guess: leave it and reply with what you would have done.
4. **Review-bot comments** (automated reviewers): classify each one as fix / dismiss / ask before acting. Ask by default on security, data, and high-severity findings.

### 3. Loop

Use the `loop` skill to pace re-checks. Pick the interval from what you're watching:

- **Active CI run**: `gh pr checks <number> --watch` blocks until the checks finish, so no separate interval is needed.
- **Awaiting reviewer**: 20–30 min heartbeat.
- **Idle but watching for new comments**: hourly.

### 4. When to stop

- Build is green, every comment resolved, branch merges cleanly → the PR is ready. Go to step 5 if the user asked for a merge, otherwise go to step 6.
- Three rounds of fix → push → recheck and it still isn't fully green → stop, summarise what's still broken, and hand control back.
- The next fix would force a design choice → pause and put it to the user with `AskUserQuestion`.

### 5. Merge (only when the user asked for a merge)

Preconditions, all required:

- Every check is green and no review comment is unresolved.
- `mergeStateStatus` is `CLEAN` and the PR is not a draft.
- `reviewDecision` is not `CHANGES_REQUESTED` or `REVIEW_REQUIRED`.

If branch protection still blocks the merge, report what blocks it. Do not work around it.

Check which merge methods the repo allows:

```bash
gh repo view --json mergeCommitAllowed,squashMergeAllowed,rebaseMergeAllowed
```

Then confirm with `AskUserQuestion` before merging. The question names the PR number and title, the check status, every commit pushed during this babysit (by SHA), and the merge method. When the repo allows more than one method, offer them as the options.

After the user confirms:

```bash
gh pr merge <number> --<method>
gh pr view <number> --json state,mergeCommit
```

Report the merge only once `state` is `MERGED`. Do not delete the branch unless the user asks.

### 6. Report

Summarize fixes applied, comments addressed, comments deferred (with reason), and the current PR status. Cite each commit by SHA.

## Hard rules

- Never merge without a confirmation given in this conversation, after the PR became ready. The request that started the babysit is not that confirmation: the branch may have gained commits since.
- Never pass `--admin` to `gh pr merge`, and never bypass a failing check by marking it as not required.
- Don't rewrite history on a branch others may have pulled. If a rebase or force-push looks necessary, clear it with the user first.
- Don't tweak a test's expected values just to get a pass. Only change an assertion when the behaviour genuinely changed and the assertion was pinned to the old behaviour.
- Never skip hooks (`--no-verify`).
- Any code this skill changes follows `CLAUDE.md` (Method): the domain's words (DDD), the rule in `specs/` updated in the same change when behaviour changes (SDD), and a test for what changed, run before reporting (TDD). A review comment that asks for a behaviour change is not a mechanical fix: it needs its spec rule and its test.
- `gh pr ready` only when all checks are green and no unresolved review comments remain.
