---
name: create-pr-with-review
description: Use when the user asks to create a PR or open a new PR. Runs lint, build, unit and integration tests locally first, and checks that the change follows DDD, SDD and TDD (domain terms, spec rules, tests). Only opens the PR if all checks pass, then immediately dispatches a review subagent to surface security, code quality, domain, spec, test and architecture issues, ranked Critical / High / Medium.
---

# Create PR with Review

## Overview

Two-phase PR creation:

1. **Pre-flight**: lint, build, unit tests and integration tests must all pass locally, and the change must come with its tests, before the PR is opened.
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
| `Makefile` with target | `make lint` | `make build` | `make test`, then `make test-integration` |
| `Cargo.toml` | `cargo clippy --workspace --all-targets -- -D warnings` | `cargo build --workspace` | `cargo test --workspace`, then `cargo test --workspace --features integration` |
| `package.json` (web/) | `npm run lint` (if defined), `npm run typecheck` | `npm run build` | `npm test` |

Integration tests need `FORGEBOX_TEST_DATABASE_URL` pointing at a PostgreSQL with pgvector. Start a throwaway one for the run and remove it after; never point them at the development database:

```bash
docker run -d --rm --name fb-it -e POSTGRES_USER=forgebox -e POSTGRES_PASSWORD=forgebox \
  -e POSTGRES_DB=forgebox -p 127.0.0.1:15432:5432 pgvector/pgvector:pg16
FORGEBOX_TEST_DATABASE_URL='postgres://forgebox:forgebox@127.0.0.1:15432/forgebox?sslmode=disable' \
  make test-integration
docker rm -f fb-it
```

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

**Spec gate (ForgeBox: SDD, the rule comes before the code):**

Read the diff against the base. Every new or changed behaviour (a route, a status, a field, a state, a screen, a default) must be said by a numbered rule in `specs/`, changed in the same branch, in the domain's words (`CLAUDE.md`, Domain and Specs).

- A behaviour with no rule: write the rule now, from what the code does, and commit it separately (`docs(specs): record <what>`). If the rule would be a product or design decision nobody took, STOP and ask the user.
- A rule the code no longer follows: fix the code or the rule, whichever the user's intent supports; ask when it is unclear.
- A term that differs between the spec and the code (type, table, route, label): rename the code to the spec's word.

A diff that changes behaviour and touches no file in `specs/` does not get a PR.

**Test gate (ForgeBox: TDD, tests are mandatory):**

Before running the suites, read the diff against the base and check that the change comes with its tests:

- every new or changed behaviour has a unit test (Rust: `#[cfg(test)] mod tests`, `rstest`; dashboard: a `*.test.ts` next to a plain `.ts` module);
- a change to SQL, a migration, a store, a route, a client for an outside service or the wiring between crates has an integration test (crate `tests/` behind the `integration` feature, gateway route tests, `wiremock`);
- a bug fix has a test that fails without it;
- no test was deleted, `#[ignore]`d, skipped or loosened without the spec saying the behaviour changed.

If tests are missing, write them now, run them, and commit them separately (`test: cover <what>`). A diff that changes behaviour and touches no test file does not get a PR.

Then run the integration suite along with the unit suite. If it cannot run (no Docker, no database), STOP and tell the user: do not open the PR on unit tests alone, and never report integration tests as passed when they were not run.

**Build / test failures — never auto-fix.** Stop and report. Never make a suite green by weakening a test.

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
- Run `gh pr create --base <default-branch> --assignee @me --title ... --body ...` using the project's commit-message style (check `git log --oneline -5` for reference). The author of the PR is always its assignee: every PR Claude creates gets `--assignee @me`; a PR created without it gets `gh pr edit <n> --add-assignee @me`.
- Capture the PR URL and number.

### Step 5 — Dispatch the review subagent

Immediately after the PR is created, dispatch a subagent. Prefer `pr-code-reviewer` if available; otherwise `general-purpose` or `code-review:code-review`.

Brief the subagent with:

- The PR URL and number.
- The base ref and head ref.
- Instruction to review on **six axes**, the three disciplines of `CLAUDE.md` (Method) being blocking:
  1. **Security** — auth, input validation, secrets, injection, timing attacks, RBAC bypass.
  2. **Code quality** — any comment left in source code (forbidden by CLAUDE.md), bugs, dead code, error handling gaps, race conditions.
  3. **Tests (TDD)** — apply section 5 of `.claude/commands/review.md`. For each new or changed behaviour and each spec rule touched, name the unit test and, where required, the integration test that proves it. A missing test is at least High; Critical when the untested code moves data, checks access, handles a secret or runs a migration. Flag tests that cannot fail, that only cover the happy path, or that were deleted, ignored or loosened. The subagent runs the suites itself and reports the real results.
  4. **Architecture** — boundary violations, abstraction leaks, coupling, deviations from established patterns in the repo.
  5. **Domain (DDD)** — apply section 1 of `.claude/commands/review.md`: one word per concept and the spec's word everywhere, one owning crate per concept, rules as types and pure functions in the domain rather than in handlers, queries or components, state changes named as domain actions and atomic, no I/O in domain logic.
  6. **Spec (SDD)** — apply section 2 of `.claude/commands/review.md`: every new or changed behaviour is said by a numbered rule in `specs/` changed in the same branch; the code does what the rule says and nothing more; gaps and reasons are recorded. A behaviour with no rule, or a rule the code contradicts, is at least High.
- Output format: findings grouped under `### Critical`, `### High`, `### Medium`. Skip Low. Each finding cites `file:line — <one-line summary> (<axis>)`.

### Step 6 — Present results

Show the user:

```
✅ Pre-flight: lint / build / unit tests (N passed) / integration tests (N passed) / web tests (N passed)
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
- **Opening a PR without tests.** "It is a small change" is not a reason; small changes break too.
- **Counting unit tests as integration tests.** A mock does not prove SQL, a migration or a route.
- **Reporting a suite that was not run.** Say it was not run and why.
- **Running review before push.** The review must see the pushed PR head.
- **Silently substituting commands.** If `make lint` doesn't exist, say so.
- **Including Low findings.** Only Critical / High / Medium.
- **Forgetting the spec check.** The spec and domain axes are non-optional here.
- **Writing the spec after the fact to match whatever the code does.** The spec gate records a missed rule; it does not launder a decision nobody took.
