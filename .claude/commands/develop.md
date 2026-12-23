# Feature Development (DDD, SDD, TDD)

Build a ForgeBox feature across the stack (Rust backend in `crates/`, SvelteKit dashboard in `web/`) with the three disciplines of `CLAUDE.md`, in this order:

1. **DDD** — name the domain: its terms, its owner, its rules.
2. **SDD** — write those rules in `specs/` before any code.
3. **TDD** — turn each rule into a failing test, then write the code that makes it pass.

Each one feeds the next: the spec is written in the domain's words, and every spec rule becomes a test. `CLAUDE.md` is the authority for the rules themselves; this command gives the order of work and the gates.

Your argument is: $ARGUMENTS

---

## Gates (non-negotiable)

Do not move to the next phase, commit, or report the feature as done while a gate is open.

**Domain gate (DDD)**
- Every concept has one name, taken from `specs/` or added to it first. The same word is used in types, tables, routes and UI copy.
- Every concept has one owning crate. Other crates reach it through a trait.
- Every rule (validation, state transition, invariant) is a type or a pure function in the owning crate, not a branch in a handler, a query or a component.

**Spec gate (SDD)**
- The numbered rules exist in `specs/` before the code that implements them.
- The code does what the spec says and nothing more. Behaviour you find you need goes into the spec first.
- What is not built is recorded as a gap in the spec.
- Spec and code land in the same commit.

**Test gate (TDD)**
- Every new or changed behaviour has a unit test that was seen failing before the code existed.
- It has an integration test when it touches SQL or a migration, a store, an HTTP or WebSocket route, a call to an outside service, or the wiring between crates.
- A bug fix starts with a test that reproduces the bug.
- The suites were run, by you, after the last edit, and pass. Report the exact commands and their real results. "Should pass" is not a result.
- A suite that cannot run is said so, and the work is reported as not verified. Never skip, delete, `#[ignore]` or weaken a test to get a pass.

## Phase 1: Domain (DDD)

Before the spec and before any code:

1. **Bounded context.** Which crate owns the feature (`fb-storage`, `fb-gateway`, `fb-engine`, `fb-vm`, `fb-github`, `web/`…)? If it spans several, say which one defines each concept and which trait the others use.
2. **Ubiquitous language.** List the terms. Check each against `specs/` and `specs/MANIFEST.md`: reuse the existing word, never a synonym. A new term is defined in the spec in one sentence.
3. **Records and value objects.** What are the domain objects? Which values are constrained (a closed set becomes an enum, a constrained string gets a parsing constructor) so that an invalid state cannot be built?
4. **Invariants.** Which rules must always hold? Each one is a pure function or a type, and at least one test.
5. **Actions and consistency.** What changes state? Name each action in the domain's words (`take`, `send`, `reject`), not as CRUD. Whatever must be all-or-nothing is one store operation.
6. **Boundaries.** What is infrastructure (PostgreSQL, HTTP, an outside service)? It sits behind a trait; the domain logic does no I/O.

Write a short domain summary and get the user's confirmation.

## Phase 2: Spec (SDD)

1. Read the relevant chapter of `specs/`, and `specs/MANIFEST.md` for anything touching product scope.
2. Write or change the numbered rules (`X.0.0-<name>.md`, `## X.Y.0`, `### X.Y.Z`) in the terms of Phase 1: the records and their fields, the rules, the API contract (routes, bodies, every status), the screens, and the reason behind each decision.
3. Record what stays unbuilt in the chapter's gaps, and what is undecided in its open questions.
4. Next to your plan, note for each rule the test that will prove it.

Get the user's confirmation on any rule that is a product or design decision. From here on, the spec is the contract: if the code needs a behaviour the spec does not have, go back and write the rule first.

## Phase 3: Backend (Rust), test first (TDD)

Work inside out, Red → Green → Refactor at every step: write the test, run it and watch it fail for the right reason, write the minimum code to pass, then refactor with the tests green.

### 3.1 Domain and pure logic

Tests in `#[cfg(test)] mod tests` next to the code, table-driven with `rstest` (`#[rstest]` + `#[case]`). One case per rule of the spec and per refusal.

### 3.2 Storage

1. Traits and records in the owning crate (`fb-storage` for persistence; never in `fb-sdk` without an RFC). Mocks come from the trait (`mockall`, behind the crate's `mocks` feature).
2. **Integration tests against a real PostgreSQL**, in the crate's `tests/`, behind the `integration` feature. No mock stands in for SQL. Cover the round trip, every refusal, uniqueness and foreign keys, and concurrency when an action must be atomic (several tasks racing, one winner).
3. A migration gets a test that runs it on a database in the previous shape.

### 3.3 Gateway routes

1. Tests first in `crates/fb-gateway/src/tests/`, through the real router with the fakes of `tests/fakes.rs` (`TestApp`).
2. One test per status the spec lists for the route, plus the response body, and that nothing secret is returned or logged.
3. Then the handler: thin. It decodes, calls the domain and the port, and maps the outcome to a status. It holds no rule.

### 3.4 Outside services

A client for an outside service is tested against a local mock server (`wiremock`), never the real service: success, each error status, pagination, timeouts.

## Phase 4: Dashboard (SvelteKit), test first (TDD)

1. Read `specs/21.0.0-design.md` and `web/DESIGN_SYSTEM.md` and invoke the `minimal-ui` skill before any screen or copy. UI labels use the domain's words.
2. **Put logic in plain `.ts` modules** under `web/src/lib/` (derivations, validation, URL building, state rules), tested with Vitest in a `*.test.ts` next to the module, table-driven with `it.each`. Components stay thin: they call these functions.
3. Types in `web/src/lib/api/types.ts` mirror the gateway's JSON exactly; client functions in `web/src/lib/api/client.ts`.
4. Check the screen in a real browser before calling it done: the flow works, errors show, nothing overflows.

## Phase 5: Prove it

Run all of these after the last edit, and fix what fails:

```bash
make lint                      # rustfmt --check + clippy -D warnings
make test                      # unit and route tests
make test-integration          # needs FORGEBOX_TEST_DATABASE_URL
cd web && npm run typecheck && npm test && npm run build
```

Integration tests need a PostgreSQL with pgvector. Use a throwaway one, never the development database:

```bash
docker run -d --rm --name fb-it -e POSTGRES_USER=forgebox -e POSTGRES_PASSWORD=forgebox \
  -e POSTGRES_DB=forgebox -p 127.0.0.1:15432:5432 pgvector/pgvector:pg16
FORGEBOX_TEST_DATABASE_URL='postgres://forgebox:forgebox@127.0.0.1:15432/forgebox?sslmode=disable' \
  make test-integration
docker rm -f fb-it
```

Then close the loop between the three disciplines. For every rule written in Phase 2, name the code that implements it and the test that proves it. A rule with no test, a behaviour with no rule, or a term that differs between spec and code is unfinished work: fix it, or record it as a gap in the spec and say so.

## Phase 6: Review and commit

When the feature is complete and you are asked to commit, first launch a sub-agent running the `/review` command. It checks the domain, the spec and the tests, runs the suites itself, and treats a gap in any of the three as critical. Do not commit until it passes; fix what it finds.

Then stage the relevant files (be specific, no `git add -A`), with the spec change in the same commit as the code, and write a conventional commit message: `feat(<scope>): <description>` or `fix(<scope>): <description>`.

## Final report

Say, in this order: what was built; the spec rules added or changed; the test commands you ran and their results (counts, failures); what could not be verified and why; what remains a gap in the spec.
