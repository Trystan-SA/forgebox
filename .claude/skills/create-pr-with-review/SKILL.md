---
name: create-pr-with-review
description: Use when the user asks to create a PR or open a new PR. Runs lint, build, and test locally first. Only opens the PR if all checks pass, then immediately dispatches a review subagent to surface security, code quality, architecture, and domain/business-rule issues, ranked Critical / High / Medium.
---

# Create PR with Review

## Overview

Two-phase PR creation:

1. **Pre-flight**: lint, build, test must all pass locally before the PR is opened.
2. **Post-create**: a review subagent inspects the just-pushed branch and returns a prioritized issue list (Critical / High / Medium).
3. **Fix**: Claude fixes the findings itself and pushes, asking the user only when a finding forces a structuring choice.

If pre-flight fails, **do not push, do not open the PR**. Report the failure and stop.

## When to Use

Trigger on user messages like:

- "create a PR"
- "create a new PR"
- "open a PR"
- "PR for that"
- "make a PR"

Do NOT trigger for: amending an existing PR, force-pushing to an existing PR, drafting commits without intent to PR.

## Workflow

### Step 1 — Detect commands

Look for a `Makefile` at the repo root first. If common targets exist (`lint`, `build`, `test`), use them. Otherwise fall back to language-defaults based on what's in the repo:

| Stack signal | Lint | Build | Test |
|---|---|---|---|
| `Makefile` with target | `make lint` | `make build` | `make test` |
| `Cargo.toml` | `cargo clippy --workspace --all-targets -- -D warnings` | `cargo build --workspace` | `cargo test --workspace` |
| `package.json` (web/) | `npm run lint` (if defined) | `npm run build` | `npm test` (if defined) |

Run only the commands that actually exist. If a command is missing for a stack present in the diff, note it explicitly — do not fabricate one.

For monorepos with both backend and frontend changes (e.g. Rust + web/), run both sets in parallel.

### Step 2 — Run pre-flight checks

Run lint → build → test. Stop on the first failure that can't be auto-fixed.

**Lint failures — try auto-fix first:**

When lint fails, classify the failure before stopping:

1. **Auto-fixable code issues** (formatting, unused imports, simple style violations): re-run with the linter's fix flag.
   - ESLint: `npm run lint -- --fix` or `npx eslint . --fix`
   - clippy: `cargo clippy --fix --allow-dirty --workspace`
   - rustfmt: `cargo fmt --all`

   After auto-fix, stage the modified files in a separate fixup commit (`style: auto-fix lint`) and re-run lint to confirm clean. If auto-fix changes files, do not silently fold them into an existing commit — they belong in their own commit so the diff is auditable.

2. **Environmental failures** (missing binary, missing module, broken install, version mismatch): the lint tool itself is broken, not the code. Note it explicitly, skip lint for this run, and proceed to build / test. Surface this in the final summary as "lint skipped — <reason>".

3. **Unfixable code issues** (rule violations the autofixer can't resolve, e.g. type errors masquerading as lint, logic-level rules): show the actionable lines and STOP. Wait for user.

**Comment gate (ForgeBox: no comments in source code):**

Before lint, scan the diff against the base for added comments (`//`, `///`, `//!`, `/* */`, `<!-- -->`; ignore functional directives). If any exist, run the `no-comments` skill on the diff: it deletes them and moves every decision, constraint or workaround into the relevant `specs/` chapter. Commit the result separately (`refactor: strip comments, record decisions in specs`), then re-run lint, build and test.

**Build / test failures — never auto-fix.** Stop and report.

If a check stops the run:
- Show which check failed and the relevant error output (truncate to the actionable lines).
- **STOP**. Do not push. Do not open the PR.
- Wait for the user to fix or override.

### Step 3 — Verify branch state

Confirm:
- Current branch is not the default branch (`main` / `master`). If it is, ask the user to create a feature branch first.
- Working tree is clean (`git status --porcelain` empty). If not, list what's uncommitted and ask before continuing.
- Commits exist that aren't on the base branch.

### Step 4 — Create the PR

If all checks pass:
- Push the branch with `-u` if it has no upstream.
- Run `gh pr create --base <default-branch> --title ... --body ...` using the project's commit-message style (check `git log --oneline -5` for reference).
- Capture the PR URL and number.

### Step 5 — Dispatch the review subagent

Immediately after the PR is created, dispatch a subagent. Prefer `pr-code-reviewer` if available; otherwise `general-purpose` or `code-review:code-review`.

Brief the subagent with:

- The PR URL and number.
- The base ref and head ref.
- Instruction to review on **four axes**:
  1. **Security** — auth, input validation, secrets, injection, timing attacks, RBAC bypass.
  2. **Code quality** — any comment left in source code (forbidden by CLAUDE.md), bugs, dead code, error handling gaps, race conditions, test coverage of new logic.
  3. **Architecture** — boundary violations, abstraction leaks, coupling, deviations from established patterns in the repo.
  4. **Domain / business rules** — for projects with a `/specs/` directory or equivalent, verify the change matches the spec; flag undocumented behavior changes.
- Output format: findings grouped under `### Critical`, `### High`, `### Medium`. Skip Low. Each finding cites `file:line — <one-line summary> (<axis>)`.

### Step 6 — Present results

Show the user:

```
✅ Pre-flight: lint / build / test passed
✅ PR opened: https://github.com/owner/repo/pull/N

### Critical
- crates/fb-gateway/src/auth.rs:88 — token comparison uses == (security: timing attack)

### High
- crates/fb-storage/src/core.rs:621 — SQL built with format! using untrusted filter (security: injection-adjacent)

### Medium
- specs/2.0.0-foo.md — change adds new endpoint not reflected in spec (domain)
```

If the review returns no issues, say so explicitly: `Review returned no Critical/High/Medium findings.`

### Step 7 — Fix the findings

Do not hand the list back and wait. Fix every Critical, High and Medium finding yourself, on the PR branch.

1. **Verify each finding** against the code first. Drop the ones that are wrong or already accepted by the spec, and say so in the summary.
2. **Fix by default.** A finding with one reasonable fix (bug, stale doc, missing test, missing timeout, comment in source, spec mismatch, hardening) is fixed without asking. Update the spec and docs in the same commit (CLAUDE.md spec workflow).
3. **Ask only for structuring choices.** Stop and use `AskUserQuestion` when a fix:
   - has several valid designs with different consequences (data model, public API, security posture, user-visible behavior or design),
   - changes `crates/fb-sdk/` or a documented product decision (`specs/MANIFEST.md`),
   - removes or reshapes something the user asked for.
   Fix everything else first, then ask one grouped question for the open choices, with a recommended option.
4. **Re-run pre-flight** (lint, build, test), commit the fixes in one separate commit (`fix: address review findings`), push, and update the PR description if the scope changed.
5. **Do not re-dispatch** the reviewer unless a fix was large or touched security-sensitive code.

Final report: what was fixed (one line each), what was dropped and why, what is waiting on a user choice.

## Common Mistakes

- **Listing findings and stopping.** The user wants them fixed, not read back.
- **Asking about obvious fixes.** One reasonable fix means do it.
- **Fixing without verifying.** Reviewer findings can be wrong.

- **Skipping pre-flight on "small" changes.** A successful no-op build is still proof.
- **Running review before push.** The review must see the pushed PR head.
- **Silently substituting commands.** If `make lint` doesn't exist, say so.
- **Including Low findings.** Only Critical / High / Medium.
- **Forgetting the spec check.** The domain axis is non-optional here.
