---
name: ux-initiative
description: Use whenever the user asks to implement, change, fix or redesign anything the user sees or touches in web/ (screen, form, component, interaction, layout, "this is wrongly designed", "improve the UX"). Makes the work complete and verified instead of literal and minimal. Applies after minimal-ui and alongside web/DESIGN_SYSTEM.md.
---

# UX initiative

A UI request names a symptom, not the whole job. Doing only the literal edit, or reporting work that was never looked at, forces the user to come back and find that nothing really changed. Own the result: the user must not have to review behind you.

`minimal-ui` decides what is shown. This skill decides how far to go and how to prove it.

## Process

1. **Audit the whole element, not the sentence.** Read the component, its states and its spec chapter. List what a user would trip on, beyond what was named: affordance, hierarchy, alignment, spacing, copy, states, keyboard, contrast, narrow widths.
2. **Decide, do not ask.** "Wrongly designed" with no detail is a brief to fix it, not a question. Pick the direction from `specs/21.0.0-design.md`, `web/DESIGN_SYSTEM.md`, the neighbouring screens and common sense. Ask only when the answer changes the product and cannot be inferred, once, in one card.
3. **Make every control say what it does.** A thing that opens looks like it opens (visible chevron, hover and focus state, open state shown). A primary action is the only filled button. A destructive or rare action is quiet. A disabled thing shows why. Nothing is a bare link where a button belongs.
4. **Cover all the states, not the happy path.** Empty, loading, error, long text, many items, disconnected, no permission, hover, focus, active, disabled, open. Name the ones that do not apply.
5. **Follow the design system, then go further inside it.** Use its tokens, mixins and global classes. Missing component: build it as a reusable component with the same tokens, not a one-off style.
6. **Look at it.** A typecheck proves nothing about a design. Run the app (`run` skill or `docker compose -f docker-compose.dev.yml up`), open the screen in the browser tool, and check: default state, each state of step 4, a narrow width, keyboard focus. Fix what is wrong and look again. If the app cannot run, say so in the first line of the report and do not call the change done.
7. **Land it like any change.** Domain term, spec rule, test, in this order (DDD, SDD, TDD); logic in `web/src/lib/*.ts` with a `*.test.ts`. Run `npm run typecheck` and `npm test`.
8. **Report outcomes, not edits.** Say what the user will now see and do, what was checked in the browser, and what was not. Never say "done" for what was only typed.

## When the work is large or visual

Before touching code, draft the design (a `/design` artifact or a short description of states) when more than one reasonable direction exists or the change spans several screens. Show it, take the answer, then implement. For a small fix, skip this and just do the work.

## Do not

- Do the single literal edit and stop when the surrounding element is plainly off.
- Leave a sibling inconsistent with what was just fixed (same pattern elsewhere in `web/`): fix it in the same change or list it.
- Add decoration, copy or options to look thorough: `minimal-ui` still wins on what is shown.
- Claim a visual result from reading code.
