import type {
	LineSkill,
	Automation,
	EntryForm,
	EntryKind,
	EntryRequest,
	ExitKind,
	ExitRequest,
	Factory,
	FactoryEntry,
	FactoryExit,
	FactoryLine,
	HarnessKind,
	LineRequest,
	RouterMode,
	Spot,
	ReviseFactoryRequest,
	Unit
} from '#lib/api/types';

import { cleanedForm, formProblem } from '#lib/work/form';
import { keyOf } from '#lib/work/layout';
import { linkRefusal, linkedLines, unlinkedLines, withoutLinksTo, type Refusal } from '#lib/work/links';
import type { Edge } from '#lib/work/flow';
import { cleanRouter, newRouter, withLinkCut as cutLink, withTargetAdded, routerProblem, withMode, withTargetsRemoved } from '#lib/work/router';

export const MAX_ENTRY_NAME = 60;

export const ENTRY_KINDS: { kind: EntryKind; label: string }[] = [
	{ kind: 'manual', label: 'Manual' },
	{ kind: 'github', label: 'GitHub' },
	{ kind: 'linear', label: 'Linear' },
	{ kind: 'notion', label: 'Notion' },
	{ kind: 'sentry', label: 'Sentry' }
];

export const EXIT_KINDS: { kind: ExitKind; label: string }[] = [
	{ kind: 'message', label: 'Send a message' },
	{ kind: 'merge', label: 'Merge' },
	{ kind: 'pull_request', label: 'Open a pull request' }
];

export function kindLabel(kind: EntryKind | ExitKind): string {
	return (
		ENTRY_KINDS.find((k) => k.kind === kind)?.label ??
		EXIT_KINDS.find((k) => k.kind === kind)?.label ??
		kind
	);
}

export interface Draft {
	name: string;
	entries: FactoryEntry[];
	exits: FactoryExit[];
	lines: FactoryLine[];
}

const FRESH = 'new:';

export function isFresh(node: { id: string }): boolean {
	return node.id.startsWith(FRESH);
}

export function draftOf(factory: Factory): Draft {
	return {
		name: factory.name,
		entries: (factory.entries ?? []).map((e) => ({ ...e })),
		exits: (factory.exits ?? []).map((e) => ({ ...e })),
		lines: (factory.lines ?? []).map((l) => ({ ...l, next: [...(l.next ?? [])] }))
	};
}

function nextFreshId(nodes: { id: string }[]): string {
	const numbers = nodes
		.filter(isFresh)
		.map((e) => Number(e.id.slice(FRESH.length)) || 0);
	return `${FRESH}${Math.max(0, ...numbers) + 1}`;
}

export function withEntry(draft: Draft, kind: EntryKind, lineId = '', name = ''): Draft {
	const entry = {
		id: nextFreshId(draft.entries),
		kind,
		name: name || kindLabel(kind),
		line_id: lineId,
		detached: lineId === '',
		form: null,
		at: null
	};
	return { ...draft, entries: [...draft.entries, entry] };
}

export function withEntryForm(draft: Draft, id: string, form: EntryForm | null): Draft {
	return { ...draft, entries: draft.entries.map((e) => (e.id === id ? { ...e, form } : e)) };
}

export function withEntryNamed(draft: Draft, id: string, name: string): Draft {
	return {
		...draft,
		entries: draft.entries.map((e) => (e.id === id ? { ...e, name } : e))
	};
}

export function withEntryTarget(draft: Draft, id: string, lineId: string): Draft {
	return {
		...draft,
		entries: draft.entries.map((e) => (e.id === id ? { ...e, line_id: lineId, detached: false } : e))
	};
}

export function withEntryDetached(draft: Draft, id: string): Draft {
	return {
		...draft,
		entries: draft.entries.map((e) => (e.id === id ? { ...e, line_id: '', detached: true } : e))
	};
}

export function withExitDetached(draft: Draft, id: string): Draft {
	return {
		...draft,
		exits: draft.exits.map((e) => (e.id === id ? { ...e, line_ids: [], detached: true } : e))
	};
}

export function withExitTarget(draft: Draft, id: string, lineId: string): Draft {
	return {
		...draft,
		exits: draft.exits.map((e) =>
			e.id === id
				? { ...e, line_ids: e.line_ids.includes(lineId) ? e.line_ids : [...e.line_ids, lineId], detached: false }
				: e
		)
	};
}

export function withExitUnfed(draft: Draft, id: string, lineId: string): Draft {
	return {
		...draft,
		exits: draft.exits.map((e) => {
			if (e.id !== id) return e;
			const line_ids = e.line_ids.filter((l) => l !== lineId);
			return { ...e, line_ids, detached: line_ids.length === 0 };
		})
	};
}

export function withLink(draft: Draft, a: Moved, b: Moved): Draft | null {
	if (a.kind === 'line' && b.kind === 'line') {
		const lines = linkedLines(draft.lines, a.id, b.id);
		return lines ? { ...draft, lines } : null;
	}
	const kinds = [a.kind, b.kind];
	const line = a.kind === 'line' ? a : b.kind === 'line' ? b : null;
	if (!line || kinds.filter((k) => k === 'line').length !== 1) return null;
	const other = line === a ? b : a;
	if (other.kind === 'entry') return withEntryTarget(draft, other.id, line.id);
	if (other.kind === 'exit') return withExitTarget(draft, other.id, line.id);
	return null;
}

function forgetting(line: FactoryLine, ids: string[]): FactoryLine {
	return line.router ? { ...line, router: withTargetsRemoved(line.router, ids) } : line;
}

export function withLinkCut(draft: Draft, lineId: string, route: string, target: string): Draft {
	return {
		...draft,
		lines: draft.lines.map((l) =>
			l.automation_id === lineId && l.router ? { ...l, router: cutLink(l.router, route, target) } : l
		)
	};
}

export type LinkEnd = 'from' | 'to';

export function relinkable(edge: Edge): LinkEnd[] {
	if (edge.type === 'route') return ['from', 'to'];
	if (edge.type === 'io') return [edge.from.kind === 'entry' ? 'to' : 'from'];
	return [];
}

export function removesLink(edge: Edge): boolean {
	return edge.type === 'route' || edge.type === 'io' || edge.type === 'chain';
}

export function withUnlink(draft: Draft, edge: Edge): Draft | null {
	if (edge.type === 'chain') return withLineUnlinked(draft, edge.from.id, edge.to.id);
	const end = relinkable(edge)[0];
	return end ? withRelink(draft, edge, end, null) : null;
}

export function withRelink(draft: Draft, edge: Edge, end: LinkEnd, drop: Moved | null): Draft | null {
	if (!relinkable(edge).includes(end)) return null;
	if (edge.type === 'route') return routeRelinked(draft, edge, end, drop);
	const moved = edge.from.kind === 'entry' ? edge.from : edge.to;
	if (drop === null) {
		return moved.kind === 'entry'
			? withEntryDetached(draft, moved.id)
			: withExitUnfed(draft, moved.id, edge.from.id);
	}
	if (drop.kind !== 'line') return null;
	const exists = draft.lines.some((l) => l.automation_id === drop.id);
	if (!exists) return null;
	return moved.kind === 'entry'
		? withEntryTarget(draft, moved.id, drop.id)
		: withExitTarget(withExitUnfed(draft, moved.id, edge.from.id), moved.id, drop.id);
}

function routeRelinked(draft: Draft, edge: Edge, end: LinkEnd, drop: Moved | null): Draft | null {
	const router = edge.from.id;
	const old = edge.to.id;
	const cut = withLinkCut(draft, router, edge.route ?? '', old);
	if (drop === null) return cut;
	if (drop.kind !== 'line') return null;
	if (end === 'from') return null;
	if (drop.id === router || !draft.lines.some((l) => l.automation_id === drop.id)) return null;
	if (drop.id === old) return null;
	return {
		...cut,
		lines: cut.lines.map((l) =>
			l.automation_id === router && l.router ? { ...l, router: withTargetAdded(l.router, edge.route ?? '', drop.id) } : l
		)
	};
}

export function withRouterMode(draft: Draft, id: string, mode: RouterMode): Draft {
	return {
		...draft,
		lines: draft.lines.map((l) => {
			if (l.automation_id !== id || !l.router) return l;
			const router = withMode(l.router, mode);
			return mode === 'agent'
				? { ...l, router, harness: l.harness ?? DEFAULT_HARNESS }
				: { ...l, router, harness: null, model: '', body: '' };
		})
	};
}

function exitWithout(exit: FactoryExit, lines: Set<string>): FactoryExit {
	if (!exit.line_ids.some((l) => lines.has(l))) return exit;
	const line_ids = exit.line_ids.filter((l) => !lines.has(l));
	return { ...exit, line_ids, detached: line_ids.length === 0 };
}

export function withoutNodes(draft: Draft, nodes: Moved[]): Draft {
	const ids = (kind: Moved['kind']) => new Set(nodes.filter((n) => n.kind === kind).map((n) => n.id));
	const lines = ids('line');
	const entries = ids('entry');
	const exits = ids('exit');
	return {
		...draft,
		entries: draft.entries
			.filter((e) => !entries.has(e.id))
			.map((e) => (lines.has(e.line_id) ? { ...e, line_id: '' } : e)),
		exits: draft.exits
			.filter((e) => !exits.has(e.id))
				.map((e) => exitWithout(e, lines)),
		lines: [...lines].reduce((all, id) => withoutLinksTo(all, id), draft.lines)
			.filter((l) => !lines.has(l.automation_id))
			.map((l) => forgetting(l, [...lines]))
	};
}

export function removable(nodes: Moved[], locked: string[]): { removed: Moved[]; kept: Moved[] } {
	const kept = nodes.filter((n) => n.kind === 'line' && locked.includes(n.id));
	return { removed: nodes.filter((n) => !kept.includes(n)), kept };
}

export function placeEntries(
	entries: FactoryEntry[],
	lineIds: string[],
	fallback: string
): Record<string, FactoryEntry[]> {
	const first = lineIds[0] ?? fallback;
	const placed: Record<string, FactoryEntry[]> = {};
	for (const entry of entries) {
		const key = lineIds.includes(entry.line_id) ? entry.line_id : first;
		(placed[key] ??= []).push(entry);
	}
	return placed;
}

export function withoutEntry(draft: Draft, id: string): Draft {
	return { ...draft, entries: draft.entries.filter((e) => e.id !== id) };
}

export function withExit(draft: Draft, kind: ExitKind, lineId = '', name = ''): Draft {
	const exit = {
		id: nextFreshId(draft.exits),
		kind,
		name: name || kindLabel(kind),
		line_ids: lineId === '' ? [] : [lineId],
		detached: lineId === '',
		harness: kind === 'pull_request' ? DEFAULT_HARNESS : null,
		model: '',
		at: null
	};
	return { ...draft, exits: [...draft.exits, exit] };
}

export function withExitAgent(
	draft: Draft,
	id: string,
	patch: { harness?: HarnessKind | null; model?: string }
): Draft {
	return {
		...draft,
		exits: draft.exits.map((e) => {
			if (e.id !== id || e.kind !== 'pull_request') return e;
			const next = { ...e, ...patch };
			return patch.harness !== undefined && patch.harness !== e.harness ? { ...next, model: patch.model ?? '' } : next;
		})
	};
}

export function withExitNamed(draft: Draft, id: string, name: string): Draft {
	return {
		...draft,
		exits: draft.exits.map((e) => (e.id === id ? { ...e, name } : e))
	};
}

export function withoutExit(draft: Draft, id: string): Draft {
	return { ...draft, exits: draft.exits.filter((e) => e.id !== id) };
}

export function isBlank(shape: {
	entries: unknown[] | null;
	exits: unknown[] | null;
	lines: unknown[] | null;
}): boolean {
	return !shape.entries?.length && !shape.exits?.length && !shape.lines?.length;
}

export function withLine(draft: Draft, automation: Automation): Draft {
	if (draft.lines.some((l) => l.automation_id === automation.id)) return draft;
	const line: FactoryLine = {
		automation_id: automation.id,
		name: automation.name,
		kind: 'workflow',
		body: '',
		harness: null,
		model: '',
		router: null,
		at: null,
		next: [],
		skills: []
	};
	return { ...draft, lines: [...draft.lines, line] };
}

export const MAX_LINE_BODY = 20000;

const LINE_NAMES = { script: 'Script', agent: 'AI agent', router: 'Router' } as const;

export function withCustomLine(draft: Draft, kind: 'script' | 'agent' | 'router'): Draft {
	const line: FactoryLine = {
		automation_id: nextFreshId(draft.lines.map((l) => ({ id: l.automation_id }))),
		name: LINE_NAMES[kind],
		kind,
		body: '',
		harness: kind === 'agent' ? DEFAULT_HARNESS : null,
		model: '',
		router: kind === 'router' ? newRouter() : null,
		at: null,
		next: [],
		skills: []
	};
	return { ...draft, lines: [...draft.lines, line] };
}

export function withLineEdited(
	draft: Draft,
	id: string,
	patch: Partial<Pick<FactoryLine, 'name' | 'body' | 'harness' | 'model' | 'router'>>
): Draft {
	const reset = 'harness' in patch && !('model' in patch) ? { model: '' } : {};
	return {
		...draft,
		lines: draft.lines.map((l) =>
			l.automation_id === id ? { ...l, ...patch, ...reset } : l
		)
	};
}

export const DEFAULT_HARNESS: HarnessKind = 'claude_code';

export type LineProblem = 'name' | 'name-long' | 'harness' | 'body-long' | 'routes';

export function lineProblem(line: FactoryLine): LineProblem | null {
	if (line.kind === 'workflow') return null;
	const name = line.name.trim();
	if (name === '') return 'name';
	if ([...name].length > MAX_ENTRY_NAME) return 'name-long';
	if (line.kind === 'agent' && line.harness === null) return 'harness';
	if (line.kind === 'router' && line.router?.mode === 'agent' && line.harness === null) return 'harness';
	if ([...line.body].length > MAX_LINE_BODY) return 'body-long';
	if (line.kind === 'router' && line.router && routerProblem(line.router)) return 'routes';
	return null;
}

export type Moved = { kind: 'entry' | 'exit' | 'line'; id: string };

export function withMoved(draft: Draft, node: Moved, at: Spot): Draft {
	if (node.kind === 'entry') {
		return { ...draft, entries: draft.entries.map((e) => (e.id === node.id ? { ...e, at } : e)) };
	}
	if (node.kind === 'exit') {
		return { ...draft, exits: draft.exits.map((e) => (e.id === node.id ? { ...e, at } : e)) };
	}
	return {
		...draft,
		lines: draft.lines.map((l) => (l.automation_id === node.id ? { ...l, at } : l))
	};
}

export function withoutLine(draft: Draft, automationId: string): Draft {
	return {
		...draft,
		entries: draft.entries.map((e) => (e.line_id === automationId ? { ...e, line_id: '' } : e)),
		exits: draft.exits.map((e) => exitWithout(e, new Set([automationId]))),
		lines: withoutLinksTo(draft.lines, automationId)
			.filter((l) => l.automation_id !== automationId)
			.map((l) => forgetting(l, [automationId]))
	};
}

export function lineLinkRefusal(draft: Draft, from: string, to: string): Refusal | null {
	return linkRefusal(draft.lines, from, to);
}

export function withLineLinked(draft: Draft, from: string, to: string): Draft {
	const lines = linkedLines(draft.lines, from, to);
	return lines ? { ...draft, lines } : draft;
}

export function withLineUnlinked(draft: Draft, from: string, to: string): Draft {
	return { ...draft, lines: unlinkedLines(draft.lines, from, to) };
}

export function withLineChained(draft: Draft, anchorId: string, id: string): Draft {
	const anchor = draft.lines.find((l) => l.automation_id === anchorId);
	const line = draft.lines.find((l) => l.automation_id === id);
	if (!anchor || !line || anchorId === id) return draft;
	if (anchor.router) {
		return {
			...draft,
			lines: draft.lines.map((l) =>
				l.automation_id === anchorId && l.router ? { ...l, router: withTargetAdded(l.router, '', id) } : l
			)
		};
	}
	return withLineLinked(draft, anchorId, id);
}

export function addable(draft: Draft, automations: Automation[]): Automation[] {
	const taken = new Set(draft.lines.map((l) => l.automation_id));
	return automations.filter((a) => !taken.has(a.id));
}

export function holdsUnits(units: Unit[], factoryId: string, automationId: string): boolean {
	return units.some(
		(u) => u.place === 'factory' && u.factory_id === factoryId && u.line_id === automationId
	);
}

export type EntryProblem = 'missing' | 'too-long';

export function entryProblem(name: string): EntryProblem | null {
	const trimmed = name.trim();
	if (trimmed === '') return 'missing';
	if ([...trimmed].length > MAX_ENTRY_NAME) return 'too-long';
	return null;
}

export function factoryName(raw: string): string | null {
	const name = raw.trim();
	return name === '' ? null : name;
}

export function canSave(draft: Draft): boolean {
	return (
		draft.name.trim() !== '' &&
		draft.entries.every((e) => entryProblem(e.name) === null && formProblem(e.form) === null) &&
		draft.exits.every((e) => entryProblem(e.name) === null && (e.kind !== 'pull_request' || e.harness !== null)) &&
		draft.lines.every((l) => lineProblem(l) === null)
	);
}

function lineShape(l: FactoryLine) {
	return [l.automation_id, l.kind, l.name, l.body, l.harness, l.model, l.router, l.at?.x ?? null, l.at?.y ?? null, l.next];
}

function spotRequest(at: Spot | null): { x?: number; y?: number } {
	return at ? { x: at.x, y: at.y } : {};
}

function usesAgent(l: FactoryLine): boolean {
	return l.kind === 'agent' || (l.kind === 'router' && l.router?.mode === 'agent');
}

function lineRequest(l: FactoryLine): string | LineRequest {
	if (l.kind === 'workflow' && !l.at && l.next.length === 0) return l.automation_id;
	return {
		...spotRequest(l.at),
		id: l.automation_id,
		kind: l.kind,
		name: l.name.trim(),
		body: l.body,
		harness: usesAgent(l) ? (l.harness ?? '') : '',
		model: usesAgent(l) ? l.model : '',
		...(l.next.length > 0 ? { next: l.next } : {}),
		...(l.kind === 'router' && l.router ? { router: cleanRouter(l.router) } : {})
	};
}

export function isDirty(draft: Draft, factory: Factory): boolean {
	const saved = draftOf(factory);
	return (
		draft.name !== saved.name ||
		JSON.stringify(draft.entries) !== JSON.stringify(saved.entries) ||
		JSON.stringify(draft.exits) !== JSON.stringify(saved.exits) ||
		JSON.stringify(draft.lines.map(lineShape)) !== JSON.stringify(saved.lines.map(lineShape))
	);
}

export function requestOf(draft: Draft): ReviseFactoryRequest {
	return {
		name: draft.name.trim(),
		entries: draft.entries.map(
			(e): EntryRequest => ({
				...(isFresh(e) ? {} : { id: e.id }),
				kind: e.kind,
				name: e.name.trim(),
				line_id: e.line_id,
				...(e.detached ? { detached: true } : {}),
				...(e.form ? { form: cleanedForm(e.form).fields } : {}),
				...spotRequest(e.at)
			})
		),
		exits: draft.exits.map(
			(e): ExitRequest => ({
				...(isFresh(e) ? {} : { id: e.id }),
				kind: e.kind,
				name: e.name.trim(),
				line_ids: e.line_ids,
				...(e.detached ? { detached: true } : {}),
				...(e.kind === 'pull_request' && e.harness ? { harness: e.harness, model: e.model } : {}),
				...spotRequest(e.at)
			})
		),
		lines: draft.lines.map(lineRequest)
	};
}

type Picked = { kind: 'entry' | 'exit' | 'line'; id: string };

function idsOf(draft: Draft, kind: Picked['kind']): string[] {
	if (kind === 'entry') return draft.entries.map((e) => e.id);
	if (kind === 'exit') return draft.exits.map((e) => e.id);
	return draft.lines.map((l) => l.automation_id);
}

export function remapped<T extends Picked>(picks: T[], from: Draft, to: Draft): T[] {
	return picks.flatMap((pick) => {
		const before = idsOf(from, pick.kind);
		const after = idsOf(to, pick.kind);
		const at = before.indexOf(pick.id);
		if (at < 0 || before.length !== after.length) return [];
		return [{ ...pick, id: after[at] }];
	});
}

export function withLineSkills(draft: Draft, lineId: string, skills: LineSkill[]): Draft {
	return {
		...draft,
		lines: draft.lines.map((l) => (l.automation_id === lineId ? { ...l, skills } : l))
	};
}

function idMap(from: { id: string }[], to: { id: string }[]): Map<string, string> {
	const map = new Map<string, string>();
	if (from.length !== to.length) return map;
	from.forEach((node, index) => map.set(node.id, to[index].id));
	return map;
}

export function rebased(current: Draft, sent: Draft, saved: Draft): Draft {
	const entries = idMap(sent.entries, saved.entries);
	const exits = idMap(sent.exits, saved.exits);
	const lines = idMap(
		sent.lines.map((l) => ({ id: l.automation_id })),
		saved.lines.map((l) => ({ id: l.automation_id }))
	);
	const line = (id: string) => lines.get(id) ?? id;
	return {
		...current,
		entries: current.entries.map((e) => ({ ...e, id: entries.get(e.id) ?? e.id, line_id: line(e.line_id) })),
		exits: current.exits.map((e) => ({ ...e, id: exits.get(e.id) ?? e.id, line_ids: e.line_ids.map(line) })),
		lines: current.lines.map((l) => ({
			...l,
			automation_id: line(l.automation_id),
			next: l.next.map(line),
			router: l.router
				? {
						...l.router,
						routes: l.router.routes.map((r) => ({ ...r, to: r.to.map(line) })),
						otherwise: l.router.otherwise.map(line)
					}
				: null
		}))
	};
}
