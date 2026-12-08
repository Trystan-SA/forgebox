import type { FactoryEntry, FactoryExit, FactoryLine } from '#lib/api/types';

export interface Spot {
	x: number;
	y: number;
}

export interface Rect extends Spot {
	w: number;
	h: number;
}

export type NodeKind = 'entry' | 'line' | 'exit';

export const SIZE: Record<NodeKind, { w: number; h: number }> = {
	entry: { w: 192, h: 48 },
	line: { w: 192, h: 72 },
	exit: { w: 216, h: 48 }
};

const MARGIN = 48;
const STACK = 72;
const LINK_GAP = 48;
const EXIT_GAP = 48;
const FAR = 100000;
const PADDING = 160;

export function keyOf(kind: NodeKind, id: string): string {
	return `${kind}:${id}`;
}

export function clampSpot(spot: Spot): Spot {
	return {
		x: Math.round(Math.min(FAR, Math.max(-FAR, spot.x))),
		y: Math.round(Math.min(FAR, Math.max(-FAR, spot.y)))
	};
}

export function layoutOf(
	entries: FactoryEntry[],
	exits: FactoryExit[],
	lines: FactoryLine[]
): Record<string, Spot> {
	const ids = lines.map((l) => l.automation_id);
	const entriesOf = new Map<string, FactoryEntry[]>();
	for (const entry of entries) {
		const id = ids.includes(entry.line_id) ? entry.line_id : (ids[0] ?? '');
		entriesOf.set(id, [...(entriesOf.get(id) ?? []), entry]);
	}
	const exitsOf = new Map<string, FactoryExit[]>();
	for (const exit of exits) {
		const id = exit.line_ids.find((l) => ids.includes(l)) ?? ids[ids.length - 1] ?? '';
		exitsOf.set(id, [...(exitsOf.get(id) ?? []), exit]);
	}
	const deepest = Math.max(0, ...[...entriesOf.values()].map((list) => list.length));
	const lineY = MARGIN + deepest * STACK;

	const spots: Record<string, Spot> = {};
	let x = MARGIN;
	if (lines.length === 0) {
		(entriesOf.get('') ?? []).forEach((entry, index) => {
			spots[keyOf('entry', entry.id)] = { x: MARGIN, y: MARGIN + index * STACK };
		});
		(exitsOf.get('') ?? []).forEach((exit, index) => {
			spots[keyOf('exit', exit.id)] = { x: MARGIN + SIZE.entry.w + EXIT_GAP, y: MARGIN + index * STACK };
		});
	}
	for (const line of lines) {
		const fed = entriesOf.get(line.automation_id) ?? [];
		if (fed.length > 0) {
			fed.forEach((entry, index) => {
				spots[keyOf('entry', entry.id)] = { x, y: lineY - (fed.length - index) * STACK };
			});
			x += SIZE.entry.w + LINK_GAP;
		}
		spots[keyOf('line', line.automation_id)] = { x, y: lineY };
		x += SIZE.line.w + LINK_GAP;
		const delivered = exitsOf.get(line.automation_id) ?? [];
		if (delivered.length > 0) {
			delivered.forEach((exit, index) => {
				spots[keyOf('exit', exit.id)] = { x, y: lineY + SIZE.line.h + index * STACK };
			});
			x += SIZE.exit.w + LINK_GAP;
		}
	}

	for (const entry of entries) if (entry.at) spots[keyOf('entry', entry.id)] = { ...entry.at };
	for (const exit of exits) if (exit.at) spots[keyOf('exit', exit.id)] = { ...exit.at };
	for (const line of lines) if (line.at) spots[keyOf('line', line.automation_id)] = { ...line.at };
	return spots;
}

export function rectOf(kind: NodeKind, spot: Spot): Rect {
	return { ...spot, ...SIZE[kind] };
}

export interface Bounds {
	origin: Spot;
	size: { width: number; height: number };
}

export function boundsOf(spots: Record<string, Spot>): Bounds {
	let left = 0;
	let top = 0;
	let right = 0;
	let bottom = 0;
	for (const [key, spot] of Object.entries(spots)) {
		const size = SIZE[key.split(':', 1)[0] as NodeKind];
		left = Math.min(left, spot.x);
		top = Math.min(top, spot.y);
		right = Math.max(right, spot.x + size.w);
		bottom = Math.max(bottom, spot.y + size.h);
	}
	return {
		origin: { x: left, y: top },
		size: { width: right - left + PADDING, height: bottom - top + PADDING * 2 }
	};
}

export const TOOLBAR = 48;

export function home(spots: Record<string, Spot>): Spot {
	const { origin } = boundsOf(spots);
	return { x: origin.x < 0 ? MARGIN - origin.x : 0, y: (origin.y < 0 ? MARGIN - origin.y : 0) + TOOLBAR };
}

export function extent(spots: Record<string, Spot>): { width: number; height: number } {
	let width = 0;
	let height = 0;
	for (const [key, spot] of Object.entries(spots)) {
		const size = SIZE[key.split(':', 1)[0] as NodeKind];
		width = Math.max(width, spot.x + size.w);
		height = Math.max(height, spot.y + size.h);
	}
	return { width: width + PADDING, height: height + PADDING * 2 };
}

export function portOf(kind: NodeKind, spot: Spot, side: 'in' | 'out'): Spot {
	const { w, h } = SIZE[kind];
	return { x: side === 'out' ? spot.x + w : spot.x, y: spot.y + h / 2 };
}

export function pathBetween(from: Spot, to: Spot): string {
	const dx = to.x - from.x;
	const handle = dx >= 0 ? dx / 2 : Math.min(-dx / 2, Math.max(24, Math.abs(to.y - from.y) / 2));
	return `M${from.x} ${from.y} C${from.x + handle} ${from.y} ${to.x - handle} ${to.y} ${to.x} ${to.y}`;
}

export function linkPath(from: Rect, to: Rect): string {
	return pathBetween(
		{ x: from.x + from.w, y: from.y + from.h / 2 },
		{ x: to.x, y: to.y + to.h / 2 }
	);
}
