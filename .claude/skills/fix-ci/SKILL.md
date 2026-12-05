---
name: fix-ci
description: Use when PR or branch CI checks are failing ("fix the CI", "CI is red", "checks are failing"). Finds the failing checks, inspects logs or external check links, and applies focused fixes until the checks are green.
---

# Fix CI

## Trigger

Branch or PR CI is failing and needs a fast, iterative path to green checks.

## Workflow

1. Resolve the active PR and inspect its checks:

   ```bash
   gh pr checks --json name,bucket,state,workflow,link
   ```

2. Inspect failed jobs and extract the first actionable error. Use GitHub Actions logs when available (`gh run view <run-id> --log-failed`); otherwise use the check link to identify the failing command or service.
3. Apply the smallest safe fix.
4. Push, re-check the PR check set, and repeat until green.

## Guardrails

- Fix one actionable failure at a time.
- Prefer minimal, low-risk changes before broader refactors.
- Keep `gh pr checks` as the source of truth for overall PR CI state.
- Any code this skill changes follows `CLAUDE.md` (Method): the domain's words (DDD), the rule in `specs/` updated in the same change when behaviour changes (SDD), and a test for what changed, run before reporting (TDD). A failure that reveals a bug gets a test that reproduces it before the fix.
- Never get a check green by deleting, skipping, `#[ignore]`-ing or loosening a test. Fix the code, or change the assertion only when the behaviour it pinned really changed and the spec says so.

## Output

- Primary failing job and root error
- Fixes applied in iteration order
- Current CI status and next action
