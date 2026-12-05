---
name: fix-merge-conflicts
description: Use when a branch or PR has merge conflicts ("fix the conflicts", "resolve the conflicts", a PR shown as conflicting, a merge or rebase stopped on conflicts). Resolves conflicts non-interactively, validates build and tests, and stages the resolution without pushing.
---

# Fix merge conflicts

## Trigger

Branch has unresolved merge conflicts and needs a reliable path to a buildable state.

## Workflow

1. Detect all conflicting files from `git status` and conflict markers.
2. Resolve each conflict with minimal, correctness-first edits.
3. Prefer preserving both sides when safe. Otherwise, choose the variant that compiles and keeps public behavior stable.
4. Regenerate lockfiles with package manager tools instead of hand-editing.
5. Run compile, lint, and relevant tests.
6. Stage resolved files and summarize key decisions.

## Guardrails

- Keep changes minimal and readable.
- Do not leave conflict markers in any file.
- Avoid broad refactors while resolving conflicts.
- When both sides changed the same behaviour, `specs/` decides which one holds (`CLAUDE.md`, Method). Resolve the spec's conflict first, then the code and the tests to match it; ask when the two specs disagree.
- Run the unit suites and, when the resolution touches SQL, a migration or a route, the integration suite. Report what was run.
- Do not push or tag during conflict resolution. Pushing is the caller's decision.

## Output

- Files resolved
- Notable resolution choices
- Build/test outcome
