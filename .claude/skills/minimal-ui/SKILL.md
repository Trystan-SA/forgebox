---
name: minimal-ui
description: Use before creating or changing any screen, form, empty state, error, or UI copy in web/. Keeps the interface to the minimum information and removes AI-generated UI slop. Applies alongside web/DESIGN_SYSTEM.md.
---

# Minimal UI

Every screen shows what the user needs to do the next step, and nothing else. When in doubt, cut. Information that is rarely needed goes in the docs or the spec, not on the screen.

Read `specs/21.0.0-design.md` for the design rules and `web/DESIGN_SYSTEM.md` for the look. This skill decides what is shown.

## Process

1. Name the one action the screen exists for.
2. List every element on it. Keep only what the user cannot act without.
3. For each kept element, use the shortest wording that still works.
4. Re-read the result as a first-time user. Delete one more thing.

## Rules

- One screen, one primary action. At most one secondary action.
- A label is 1 to 3 words. A button is a verb (`Continue`, `Create account`), never `Click here to proceed`.
- No subtitle that restates the title. No intro paragraph when the label is clear.
- Explain a field only if a wrong value is likely and costly. Then use one line under the field, not a collapsible, tooltip or modal.
- Say what a step is for, in one or two plain sentences next to it, whenever the user could not guess it: a code to type on another site, an access being granted, why a list is empty. Unexplained is worse than long. Keep it concrete (what happens, what they do next), not marketing.
- Never put technical identifiers (environment variable names, endpoints, status codes) in user-facing copy unless the user is the operator who must type them. Prefer words the user already uses.
- Do not announce limits, rules or internals the user has not hit (rate limits, lockouts, retry windows). Show them when they happen, in the error, with the one thing to do next.
- Errors say what happened and what to do, in one sentence, without apology or blame: `Wrong password. Try again.`
- Empty states say what is missing and why in one or two short sentences, with one action. No illustration or pep talk, except the full-page `Gate` (no project, error page), which shows the logo and one illustration (`specs/17.0.0-github.md` 17.5.6).
- Defaults over options. Do not ask what can be inferred or defaulted.
- Placeholders show an example value, not an instruction, and never repeat the label.
- No decorative copy: taglines, feature lists, welcome banners, step counters for two steps, marketing on a functional screen.
- Progressive disclosure is a last resort, not a way to keep all the text. If the content is not needed by most users, remove it.

## AI slop to remove

- Words: `seamless`, `powerful`, `effortlessly`, `Welcome to`, `Let's get started`, `Oops!`, `Please note`, `Simply`, `Unlock`, `Supercharge`.
- Exclamation marks, emoji, and filler like `Don't worry`.
- Three bullets of features under a form.
- Tooltips and help links on self-explanatory fields (buttons always have one, `specs/21.0.0-design.md`).
- A badge, a heading and a subtitle all saying the same thing.
- Loading text longer than one word, `Creating account...` included when a spinner already says it.
- Confirmation dialogs for reversible actions.

## Check before declaring done

- Can any sentence be deleted without the user getting stuck? Delete it.
- Does the screen work if all secondary text is hidden? If yes, hide it.
- Is every string present only once?
- Is copy in the same language as the rest of the app, with the same terms for the same things?
- Rules, limits and reasons removed from the UI are recorded in the matching `specs/` chapter, and the README or deployment docs if they concern the operator.
