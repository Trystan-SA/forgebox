import type { FactoryEntry, FactoryExit, Router } from '#lib/api/types';

export type Reason = 'no-input' | 'no-output' | 'no-agent';

export interface Status {
	active: boolean;
	reason: Reason | null;
}

export interface Flow {
	entries: Record<string, Status>;
	lines: Record<string, Status>;
	exits: Record<string, Status>;
}

const ON: Status = { active: true, reason: null };

export function reasonLabel(reason: Reason | null): string {
	if (reason === 'no-input') return 'No input';
	if (reason === 'no-output') return 'No output';
	if (reason === 'no-agent') return 'No agent';
	return '';
}

export interface LineNode {
	id: string;
	router: Router | null;
	next: string[];
}

export interface Edge {
	key: string;
	from: { kind: 'entry' | 'line'; id: string };
	to: { kind: 'line' | 'exit'; id: string };
	type: 'chain' | 'io' | 'route';
	label: string;
	route: string | null;
}

export function plain(...ids: string[]): LineNode[] {
	return ids.map((id, index) => ({ id, router: null, next: index < ids.length - 1 ? [ids[index + 1]] : [] }));
}

function sourcesOf(line_ids: string[], ids: string[]): string[] {
	return line_ids.filter((l) => ids.includes(l));
}

export function edgesOf(entries: FactoryEntry[], exits: FactoryExit[], lines: LineNode[]): Edge[] {
	const ids = lines.map((l) => l.id);
	const edges: Edge[] = [];
	lines.forEach((line) => {
		for (const target of line.router === null ? line.next.filter((t) => ids.includes(t)) : []) {
			edges.push({
				key: `chain:${line.id}:${target}`,
				from: { kind: 'line', id: line.id },
				to: { kind: 'line', id: target },
				type: 'chain',
				label: '',
				route: null
			});
		}
		for (const route of line.router?.routes ?? []) {
			for (const target of route.to.filter((t) => ids.includes(t))) {
				edges.push({
					key: `route:${line.id}:${route.name}:${target}`,
					from: { kind: 'line', id: line.id },
					to: { kind: 'line', id: target },
					type: 'route',
					label: route.name,
					route: route.name
				});
			}
		}
		for (const target of (line.router?.otherwise ?? []).filter((t) => ids.includes(t))) {
			edges.push({
				key: `route:${line.id}::${target}`,
				from: { kind: 'line', id: line.id },
				to: { kind: 'line', id: target },
				type: 'route',
				label: 'Otherwise',
				route: ''
			});
		}
	});
	if (ids.length === 0) return edges;
	for (const entry of entries.filter((e) => !e.detached)) {
		edges.push({
			key: `in:${entry.id}`,
			from: { kind: 'entry', id: entry.id },
			to: { kind: 'line', id: ids.includes(entry.line_id) ? entry.line_id : ids[0] },
			type: 'io',
			label: '',
			route: null
		});
	}
	for (const exit of exits.filter((e) => !e.detached)) {
		for (const source of sourcesOf(exit.line_ids, ids)) {
			edges.push({
				key: `out:${exit.id}:${source}`,
				from: { kind: 'line', id: source },
				to: { kind: 'exit', id: exit.id },
				type: 'io',
				label: '',
				route: null
			});
		}
	}
	return edges;
}

function closure(starts: string[], next: (id: string) => string[]): Set<string> {
	const seen = new Set<string>();
	const queue = [...starts];
	while (queue.length > 0) {
		const id = queue.pop() as string;
		if (seen.has(id)) continue;
		seen.add(id);
		queue.push(...next(id));
	}
	return seen;
}

export function flowOf(entries: FactoryEntry[], exits: FactoryExit[], lines: LineNode[]): Flow {
	const edges = edgesOf(entries, exits, lines);
	const between = edges.filter((e) => e.from.kind === 'line' && e.to.kind === 'line');
	const reached = new Set<string>();
	for (let changed = true; changed; ) {
		changed = false;
		for (const line of lines) {
			if (reached.has(line.id)) continue;
			const fed = edges.some((e) => e.from.kind === 'entry' && e.to.id === line.id);
			const routed = edges.some((e) => e.type === 'route' && e.to.id === line.id && reached.has(e.from.id));
			const joins = edges.filter((e) => e.type === 'chain' && e.to.id === line.id);
			if (fed || routed || (joins.length > 0 && joins.every((e) => reached.has(e.from.id)))) {
				reached.add(line.id);
				changed = true;
			}
		}
	}
	const leads = closure(
		edges.filter((e) => e.to.kind === 'exit').map((e) => e.from.id),
		(id) => between.filter((e) => e.to.id === id).map((e) => e.from.id)
	);

	const statuses: Record<string, Status> = {};
	for (const line of lines) {
		statuses[line.id] = !reached.has(line.id)
			? { active: false, reason: 'no-input' }
			: !leads.has(line.id)
				? { active: false, reason: 'no-output' }
				: ON;
	}

	const entryStatus: Record<string, Status> = {};
	const exitStatus: Record<string, Status> = {};
	for (const entry of entries) {
		const edge = edges.find((e) => e.key === `in:${entry.id}`);
		entryStatus[entry.id] = !edge
			? { active: false, reason: entry.detached ? 'no-output' : 'no-agent' }
			: statuses[edge.to.id].active
				? ON
				: { active: false, reason: statuses[edge.to.id].reason };
	}
	for (const exit of exits) {
		const sources = edges.filter((e) => e.to.kind === 'exit' && e.to.id === exit.id);
		const waiting = sources.find((e) => !reached.has(e.from.id));
		exitStatus[exit.id] =
			sources.length === 0
				? { active: false, reason: exit.detached ? 'no-input' : 'no-agent' }
				: waiting
					? { active: false, reason: statuses[waiting.from.id].reason }
					: ON;
	}

	return { entries: entryStatus, lines: statuses, exits: exitStatus };
}
