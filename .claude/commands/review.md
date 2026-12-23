# Code Review

Review all staged and unstaged changes in the current working tree of ForgeBox.

The project works by three disciplines, in order (`CLAUDE.md`, Method): **DDD** names the domain, **SDD** writes its rules in `specs/` before the code, **TDD** turns each rule into a failing test before the code. Sections 1, 2 and 5 check them. They are blocking: a gap in any of the three is a **critical** issue, whatever the size of the change.

## Review Checklist

Run through each section below. For every issue found, report it with the file path, line number, severity (critical / warning / info), and a concrete fix suggestion.

### 1. Domain (DDD, blocking)

- **Language.** List the domain terms the change introduces or uses. Is each one the word `specs/` uses? Flag every synonym, every term that differs between spec, type, table, route and UI label, and every new term the spec does not define.
- **Owner.** Is each concept defined in one crate, and reached from the others through a trait? Flag a concept defined twice, a crate reaching into another's internals, and anything added to `crates/fb-sdk/` that is not a plugin contract.
- **Rules in the domain.** Are validations, invariants and state transitions types and pure functions in the owning crate? Flag a rule that lives in a handler, in SQL only, or in a Svelte component; a closed set held as a free string; a constrained value passed around unparsed.
- **Actions.** Are state changes named after the domain action, and is what must be all-or-nothing one store operation? Flag read-then-write sequences that can interleave.
- **Boundaries.** Does domain logic do I/O? Flag any database, HTTP or outside call that is not behind a trait.

### 2. Spec (SDD, blocking)

- **Rule before code.** For each new or changed behaviour, find the numbered rule in `specs/` that says it. A behaviour with no rule is critical: the code invented it.
- **Code to spec.** For each rule the change touches, does the code do exactly that: fields, statuses, order of checks, wording of the contract? Flag every deviation in either direction.
- **Same change.** Are the spec and the code in the same diff? A stale rule left behind by this change is critical.
- **Gaps and reasons.** Is what was left unbuilt recorded in the chapter's gaps? Is the reason for each decision, constraint or workaround in the spec, since the code holds no comment?
- **Manifest.** Does anything contradict `specs/MANIFEST.md`?

### 3. Code Quality & SOLID Principles

- **Single Responsibility:** Does each function/struct/component do one thing? Flag god-functions or bloated components.
- **Open/Closed:** Are new behaviors added via extension (interfaces, composition) rather than modifying existing code?
- **Liskov Substitution:** Do interface implementations honor the full contract? No surprising side effects?
- **Interface Segregation:** Are interfaces narrow and focused? No unused methods forced on implementers?
- **Dependency Inversion:** Do modules depend on abstractions (traits: `fb-sdk` plugin traits, store traits, gateway ports), not concrete implementations?
- **DRY:** Flag duplicated logic that should be extracted (but only if it's used 3+ times — don't over-abstract).
- **Naming:** Rust: no type-name stutter (`vm::Config`, not `vm::VmConfig`), idiomatic names. Svelte: BEM-style class names matching DESIGN_SYSTEM.md.
- **Error handling (Rust):** `thiserror` in libraries, `anyhow` + `.context()` in binaries. No `unwrap`/`expect` outside tests. No swallowed error.
- **Logging (Rust):** `tracing`, structured, no global state beyond the subscriber.
- **Comments:** none in source code (`CLAUDE.md`). Any `//`, `///`, `//!`, `/* */` or `<!-- -->` added by the change is a finding; its content belongs in `specs/`.

### 4. Security

- **Injection:** Check for SQL injection, command injection, XSS, template injection.
- **Auth & AuthZ:** Are new endpoints protected by auth middleware? Are permission checks present?
- **Secrets:** No hardcoded API keys, passwords, or tokens. No secrets in logs.
- **Input validation:** All user input validated at system boundaries. Sanitize before rendering in frontend.
- **CSRF/CORS:** New routes follow existing CORS and CSRF patterns.
- **Container isolation:** If touching sandbox or tool execution code — does execution happen inside a hardened Docker container (non-root, capabilities dropped, `no-new-privileges`, no Docker socket, network allowlist)? A path that runs on the host, or any claim of isolation that is not built, is a finding; `vm.mode: local` is a recorded gap (specs 19.11.6).

### 5. Tests (TDD, blocking)

Tests are not optional in this project. A change that adds or alters behaviour without tests does not pass review, whatever its size. Report every gap below as **critical**.

**Run them yourself.** Do not trust a claim that tests pass. Run, and report the command and its real result (counts, failures):

```bash
make lint
make test
make test-integration          # needs FORGEBOX_TEST_DATABASE_URL: a throwaway PostgreSQL with pgvector, never the dev database
cd web && npm run typecheck && npm test
```

If a suite cannot be run (no Docker, no database), say so in "Tests Status" and mark the review as not passed for that part. A failing or unrun suite is critical.

The order cannot be seen in a diff, but its result can: every rule has a test, and the test fails when the rule is broken.

**Unit tests, required for:**
- every new or changed function with a rule in it: validation, parsing, state transition, derivation, error mapping;
- every new or changed rule in `specs/`: find the test that proves it, and name it;
- every bug fix: a test that fails without the fix;
- dashboard logic: it lives in a plain `.ts` module under `web/src/lib/` with a `*.test.ts` next to it. Logic left inside a component with no test is a finding.

**Integration tests, required when the change touches:**
- SQL, a migration or a store implementation: tests in the crate's `tests/`, behind the `integration` feature, against a real PostgreSQL. A mock is not a substitute. A migration needs a test on a database in the previous shape; an atomic move needs a concurrent test;
- an HTTP or WebSocket route: tests through the router in `crates/fb-gateway/src/tests/`, one per status the spec lists, including the refusals;
- a client for an outside service: tests against a local mock server (`wiremock`), covering error statuses and pagination;
- wiring between crates (`crates/forgebox/src/serve.rs`): something exercises the wired path.

**Quality of the tests.** A test that cannot fail is not a test:
- would it fail if the behaviour were removed or inverted? If not, flag it;
- does it assert the outcome (returned value, stored row, status, body), not just "no error"?
- are refusals and edge cases covered (empty, unknown id, wrong state, duplicate, someone else's record), not only the happy path?
- was a test deleted, `#[ignore]`d, skipped or loosened by this change? That is critical unless the behaviour it pinned really changed, and the spec says so.

**Conventions:** table-driven by default (`rstest` `#[case]`, Vitest `it.each`); unit tests in `#[cfg(test)] mod tests` next to the code; mocks through traits only (`mockall`); no call to a real outside service from a test.

### 6. Architecture Compliance

Verify changes respect the non-negotiable architecture decisions from CLAUDE.md:
- Container isolation is mandatory for tool execution
- Gateway is the single entry point — no new ingress paths
- No internet in sandboxes unless explicitly granted with domain allowlist
- Least privilege — deny by default, explicit grants only
- Structured logging only (`tracing`, JSON)
- Plugin interface changes in `crates/fb-sdk/` require RFC + deprecation cycle

### 7. Frontend Compliance

If frontend files are changed, read `specs/21.0.0-design.md` and `web/DESIGN_SYSTEM.md` and verify:
- Color tokens, spacing, typography match the design system
- SCSS uses `&__` BEM nesting with `vitePreprocess`
- No comment of any kind in Svelte, TS or SCSS files
- The `minimal-ui` rules hold for every new screen and string
- Svelte 5 runes (`$state`, `$derived`, `$effect`, `$props`) used correctly
- Components are accessible (aria labels, keyboard navigation)

## Output Format

Structure your review as:

```
## Review Summary
[1-2 sentence overall assessment]

## Critical Issues
[Must fix before commit — bugs, security vulnerabilities, any gap in the domain, the spec or the tests, any failing or unrun suite]

## Warnings
[Should fix — code quality, SOLID violations, missing edge cases]

## Info
[Nice to have — style suggestions, minor improvements]

## Domain Status
[The domain terms and their owning crate. Then every finding of section 1, or "consistent with specs/".]

## Tests Status
[The commands you ran and their real results. Then, for each new or changed behaviour and each spec rule touched: the unit test and, where section 5 requires one, the integration test that proves it — or "MISSING".]

## Specs Status
[For each new or changed behaviour: the spec rule that says it, or "NO RULE". For each rule touched: "matches" or the deviation. Stale rules and missing gaps.]
```

Begin by reading the git diff of all changes, run the test suites, then perform the review. The review passes only with no critical issue and every suite run and green.
