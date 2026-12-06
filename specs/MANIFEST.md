# ForgeBox Manifest

Last updated: 2026-12-06.

This file states what ForgeBox is, who it is for, and the principles it will
not trade away. It is the basis for strategic decisions: product scope,
roadmap order, naming, licensing, and what to refuse.

It is not a behaviour spec. The numbered chapters (`X.0.0-<name>.md`) describe
how the system behaves; this file describes why. A numbered chapter must not
contradict it. A decision that changes the positioning updates this file in
the same commit.

## Positioning

> **The open-source, self-hosted software factory. Every agent runs in its own
> hardened container.**

ForgeBox runs sandboxed AI factories. A factory turns an incoming request (a
ticket, a bug report, a form) into a finished piece of work (a pull request, a
test report, a question to a teammate), with every step isolated, traced, and
costed.

ForgeBox stands next to AI automation tools such as n8n, on the software
development side: it has their triggers and chained steps, and what it
produces is changes to a codebase.

## Two modes

- **Workbench**: a person changes a project directly, with the help of
  agents. Each session has its own worktree in its own hardened container. The person
  prompts a coding agent directly in its TUI (Claude Code, Codex, AGY,
  OpenCode, and others); the agent makes the diff, small or large.
- **Factory**: work is automated with skills and production lines, with
  people and agents collaborating along the way.

A **unit of work** moves between the two:

- A person takes a unit of work out of a factory, because it stalled, was
  rejected, or is waiting for a human confirmation, works on it at the
  workbench, and sends it back.
- A developer, or a product owner coding with an agent, works on a unit at
  the workbench and sends it to any factory, on the production line of their
  choice: to the review line, so that no agent develops it for them; or to
  the ticket validation line only, to check an idea.

The rules are in `16.0.0-workbench-and-factory.md`.

## Who it is for

The first audience is the product development team:

- **Developers**: software development work, from ticket to pull request.
- **Product owners**: automating parts of product definition and follow-up.
- **QA**: automating parts of testing and bug reporting.

The CTO is the person who decides to install it and who reads the statistics.

An installation belongs to one company and is open to all of it. The product
team is who the first factories are built for; it is not a limit on who may
run them.

Writing and marketing come later, through specialised tools. They extend the
platform; they do not shape its first version.

## Why the project exists

ForgeBox is open source and built to serve two purposes for its author:

- **Showcase**: demonstrate the ability to build agent harnesses and AI
  tooling, on the author's portfolio.
- **Client deployments**: be installed at freelance clients so they build
  their own factories.

The revenue is services, not hosting. A feature is worth more when it demos
well and installs easily on a client's infrastructure.

## Principles

1. **Sandboxed.** Every LLM-invoked tool runs in a hardened Docker container,
   with no network unless granted. A container shares the kernel of its host
   and is not a virtual machine: the Linux virtual machine on which the client
   installs ForgeBox is the outer boundary. Where a tool does not yet run in a
   container, the specs record the gap. The architecture rules in `CLAUDE.md`
   are the authority.
2. **Self-hosted, one company per installation.** The whole platform runs on
   infrastructure the company controls. Nothing depends on a service run by
   the project. An installation is never shared between companies.
3. **Auditable and resumable.** An operator can reconstruct what any request
   did, who started it, and what it cost. Every step is recorded as it
   happens, so any work can be picked up again from any step, whatever stopped
   it. The rules are in `15.0.0-step-journal.md`.
4. **Cost under the operator's control.** The operator chooses where
   inference comes from:
   - developers' own subscriptions (OpenAI, Claude Code, Gemini);
   - low-cost APIs (DeepSeek, Mistral);
   - Mistral when sovereignty matters.
5. **Everything is measured.** Every request is traced and monitored, and
   feeds statistics that let a CTO compare models, developers, and requests.
6. **Open and pluggable.** Apache 2.0. Providers, channels, tools, and storage
   are plugins behind the stable SDK.
7. **Scales with the company.** Processes are stateless, so capacity grows by
   adding replicas. The rules are in `14.0.0-deployment-and-scaling.md`.

## Domain model

- A **project** is a codebase the installation works on.
- A **unit of work** is one piece of work on one project: its request, its
  change (commits on its own branch), and its history. It is either on a
  workbench or in a factory.
- A **factory** is a set of workflows. Inside a factory, a workflow is called
  a **production line**.
- A **workflow** is a set of nodes.
- **Entry nodes** start a workflow: a manual form, the TUI, a GitHub hook, a
  Notion hook, Linear, Sentry, a unit of work sent from a workbench, and
  others.
- **Exit nodes** deliver its result: open a pull request, ask a team member,
  notify a user, and others.

Between entry and exit, work is done by skills, in one of two forms:

- A **skill node** runs one skill. It is a single link in the chain.
- A **skill group** gives an orchestrator a set of skills and an overall
  objective. The orchestrator picks skills on the fly and leaves the group
  once it has worked the objective through.

The current code and dashboard call a workflow an "automation". The two modes,
the unit of work and the factory record are covered by
`16.0.0-workbench-and-factory.md`. No numbered chapter covers nodes, skills,
or how a workflow is defined yet.

## Reference factories

ForgeBox ships ready-made factories modelled on two public skill packs. Both
are sets of `SKILL.md` files written for interactive coding agents, both are
MIT-licensed, and both are organised around a router that picks a flow.

| Factory | Source | Stance |
|---|---|---|
| pstack | [`cursor/plugins/pstack`](https://github.com/cursor/plugins/tree/main/pstack), by Lauren Tan (poteto) | No planning step ("the best spec is code"). Understand first, prove on the real app, run unattended and in parallel, ask the human only before irreversible actions. Stops at merge-ready. |
| Matt Pocock skills | [`mattpocock/skills`](https://github.com/mattpocock/skills) | Agree what to build before any code, through hard interviews. Spec, then thin tickets, then test-first implementation and review. |

How they map onto the domain model:

- A pack's philosophy lives in its **skills**. Each skill is usable as a skill
  node, or as a member of a skill group.
- A pack's **categories** are natural skill groups: pstack's "Get the PR
  merged" (`babysit`, `fix-ci`, `fix-merge-conflicts`, `get-pr-comments`) is
  one objective served by several skills chosen as the situation demands.
- A pack's **flows** suggest workflows: pstack's playbooks (bug fix, feature,
  investigation, opening a PR, shipping, and others) and Matt Pocock's main
  flow from idea to ship.

Neither pack covers deployment, rollout, or monitoring. pstack has no
requirements step; Matt Pocock's pack has no separate QA or end-to-end
testing. ForgeBox's entry nodes and its QA workflows are where it adds to
them.

## Decision test

Before adopting a feature, a dependency, or a change of direction, check it
against these questions. A "no" needs a written reason.

1. Does it keep every agent action inside the sandbox?
2. Can a client run it entirely on their own infrastructure?
3. Is what it does traced, and is its cost attributed to a request?
4. Does it leave the choice of inference source to the operator?
5. Does it serve developers, product owners, or QA first?
6. Does it make a factory easier to demo or to install at a client?
7. Does it keep every process stateless, so a replica can be added or lost?

## Open decisions

These are not settled. Nothing here is a commitment.

- **Project name.** ForgeBox is also the name of the CFML package registry
  (forgebox.io). "Software Fabriq" and "Fabrik" were considered on 2026-12-05;
  neither is chosen.
- **Vocabulary.** "Workflow" (this file), "production line" (the same thing
  inside a factory, 16.4.1), and "automation" (code and dashboard). One term
  has to win.
- **Subscriptions as an inference source.** Each provider's terms on using a
  personal subscription inside a third-party platform need checking before
  this is promoted to clients. No provider uses a subscription today: the
  Claude subscription provider was removed, and how a subscription signs in
  is to be redesigned (13.5.1). The providers are `anthropic-api`, `openai`
  and `ollama` (3.0.0).
- **DeepSeek and sovereignty.** The hosted DeepSeek API is low-cost but not
  sovereign. Whether it is offered alongside a sovereignty claim is undecided.
- **Per-developer statistics.** Comparing individual developers may trigger
  employee-monitoring obligations at clients (GDPR, works council in France).
  Default granularity is undecided.
- **"Ask a team member".** Listed as an exit node, but the workflow may need
  to pause and resume on the answer. Semantics are undecided. A unit of work
  waiting for a person can be taken to a workbench (16.5.1).
- **First flagship factory.** Which factory is built and dogfooded first.
- **Leaving a skill group.** What ends a group: a checkable condition, the
  orchestrator's own judgement, or a limit (budget, iterations, time), and
  where the workflow goes when the objective is not reached.
- **Principle skills.** pstack has skills that are rules rather than actions
  (`principle-*`). Whether they attach to a group, a workflow, or a factory is
  undecided.
- **Skill packs: import or rewrite.** Whether a reference factory loads the
  upstream `SKILL.md` files at a pinned version or re-expresses them as native
  nodes. Both packs change often.
- **Naming of reference factories.** Attribution is required by the MIT
  licences; using the authors' names as factory names may imply an endorsement
  they have not given.
- **Human involvement per factory.** The two packs take opposite stances
  (interview up front versus act first). Whether this is a factory-level
  setting is undecided.
