---
name: deslop
description: Remove AI-generated code slop and clean up code style
---

# Remove AI code slop

Check the diff against the branch's base and remove AI-generated slop introduced in the branch. The base is the PR's base branch, else the branch this one was cut from, else the repository's default branch. Include uncommitted changes.

## Focus Areas

- Every comment in the diff (`//`, `///`, `//!`, `/* */`, `<!-- -->`). ForgeBox allows none: delete them all, except functional directives. If a deleted comment carried a decision, constraint or workaround, move it to the relevant `specs/` chapter in the same change
- Defensive checks or try/catch blocks that are abnormal for trusted code paths
- Casts to `any` used only to bypass type issues
- Deeply nested code that should be simplified with early returns
- Other patterns inconsistent with the file and surrounding codebase

## Guardrails

- Keep behavior unchanged unless fixing a clear bug. A bug fix follows `CLAUDE.md` (Method): a test that reproduces it first, and the spec updated if the rule was wrong.
- Never remove or loosen a test as slop.
- Prefer minimal, focused edits over broad rewrites.
- After editing, rerun the checks that verified the change (tests, type check, and the driver skill for UI work) and report their results.
- Revert any edit whose check fails.
- Keep the final summary concise (1-3 sentences).