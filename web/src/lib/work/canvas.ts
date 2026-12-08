import type { Automation, EntryKind, ExitKind } from '#lib/api/types';
import { ENTRY_KINDS, EXIT_KINDS } from '#lib/work/draft';

export interface Pan {
	x: number;
	y: number;
}

export interface Size {
	width: number;
	height: number;
}

export const ORIGIN: Pan = { x: 0, y: 0 };
export const KEEP_VISIBLE = 96;
export const KEY_STEP = 64;
export const GRID = 24;

export function clampPan(pan: Pan, content: Size, view: Size, origin: Pan = ORIGIN): Pan {
	const x = Math.min(
		view.width - KEEP_VISIBLE - origin.x,
		Math.max(KEEP_VISIBLE - origin.x - content.width, pan.x)
	);
	const y = Math.min(
		view.height - KEEP_VISIBLE - origin.y,
		Math.max(KEEP_VISIBLE - origin.y - content.height, pan.y)
	);
	return { x, y };
}

export function panBy(
	pan: Pan,
	dx: number,
	dy: number,
	content: Size,
	view: Size,
	origin: Pan = ORIGIN
): Pan {
	return clampPan({ x: pan.x + dx, y: pan.y + dy }, content, view, origin);
}

export interface Wheel {
	deltaX: number;
	deltaY: number;
	deltaMode: number;
	shiftKey: boolean;
}

const LINE_PIXELS = 16;
const PAGE_PIXELS = 400;

export function wheelDelta(wheel: Wheel): Pan {
	const unit = wheel.deltaMode === 1 ? LINE_PIXELS : wheel.deltaMode === 2 ? PAGE_PIXELS : 1;
	const x = wheel.deltaX * unit;
	const y = wheel.deltaY * unit;
	return wheel.shiftKey && x === 0 ? { x: -y, y: 0 } : { x: -x, y: -y };
}

const ARROWS: Record<string, Pan> = {
	ArrowLeft: { x: KEY_STEP, y: 0 },
	ArrowRight: { x: -KEY_STEP, y: 0 },
	ArrowUp: { x: 0, y: KEY_STEP },
	ArrowDown: { x: 0, y: -KEY_STEP }
};

export function keyDelta(key: string): Pan | null {
	return ARROWS[key] ?? null;
}

export type Addition =
	| { kind: 'entry'; entry: EntryKind }
	| { kind: 'line'; automation: Automation }
	| { kind: 'script' }
	| { kind: 'agent' }
	| { kind: 'router' }
	| { kind: 'exit'; exit: ExitKind };

export type Category = 'Input' | 'Agent' | 'Output';

export interface Choice {
	group: Category;
	label: string;
	addition: Addition;
}

export function choices(addable: Automation[]): Choice[] {
	return [
		...ENTRY_KINDS.map((k) => ({
			group: 'Input' as const,
			label: k.label,
			addition: { kind: 'entry', entry: k.kind } as Addition
		})),
		{ group: 'Agent' as const, label: 'AI agent', addition: { kind: 'agent' } as Addition },
		{ group: 'Agent' as const, label: 'Script', addition: { kind: 'script' } as Addition },
		{ group: 'Agent' as const, label: 'Router', addition: { kind: 'router' } as Addition },
		...addable.map((automation) => ({
			group: 'Agent' as const,
			label: automation.name,
			addition: { kind: 'line', automation } as Addition
		})),
		...EXIT_KINDS.map((k) => ({
			group: 'Output' as const,
			label: k.label,
			addition: { kind: 'exit', exit: k.kind } as Addition
		}))
	];
}

export interface Section {
	name: Category;
	items: Choice[];
}

const ORDER: Category[] = ['Input', 'Agent', 'Output'];

export function sections(list: Choice[]): Section[] {
	return ORDER.map((name) => ({ name, items: list.filter((c) => c.group === name) })).filter(
		(section) => section.items.length > 0
	);
}

export function search(list: Choice[], query: string): Choice[] {
	const needle = query.trim().toLowerCase();
	if (needle === '') return [];
	return list.filter(
		(c) => c.label.toLowerCase().includes(needle) || c.group.toLowerCase().includes(needle)
	);
}

export interface Pick {
	kind: 'entry' | 'line' | 'exit';
	id: string;
}

export function samePick(a: Pick | null, b: Pick | null): boolean {
	return a !== null && b !== null && a.kind === b.kind && a.id === b.id;
}

export type Side = 'in' | 'out';

export interface Origin {
	from: Pick;
	side: Side;
	spot: { x: number; y: number };
}

export function categoriesFor(kind: Pick['kind'], side: Side): Category[] {
	if (kind === 'entry' && side === 'out') return ['Agent'];
	if (kind === 'line' && side === 'out') return ['Agent', 'Output'];
	if (kind === 'line' && side === 'in') return ['Input'];
	if (kind === 'exit' && side === 'in') return ['Agent'];
	return [];
}

export function canLink(from: { kind: Pick['kind']; side: Side }, to: { kind: Pick['kind']; side: Side }): boolean {
	if (from.side === to.side) return false;
	const kinds = [from.kind, to.kind];
	if (kinds.every((k) => k === 'line')) return true;
	return kinds.includes('line') && kinds.filter((k) => k === 'line').length === 1;
}

export interface Box {
	x: number;
	y: number;
	w: number;
	h: number;
}

export function marqueeBox(a: Pan, b: Pan): Box {
	return { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) };
}

export function marqueeHits(
	nodes: { key: string; rect: Box }[],
	pan: Pan,
	box: Box
): Pick[] {
	return nodes
		.filter(({ rect }) => {
			const x = rect.x + pan.x;
			const y = rect.y + pan.y;
			return x < box.x + box.w && x + rect.w > box.x && y < box.y + box.h && y + rect.h > box.y;
		})
		.map(({ key }) => pickOfKey(key));
}

export function pickOfKey(key: string): Pick {
	const [kind, ...rest] = key.split(':');
	return { kind: kind as Pick['kind'], id: rest.join(':') };
}

export function toggled(selection: Pick[], pick: Pick): Pick[] {
	return selection.some((p) => samePick(p, pick))
		? selection.filter((p) => !samePick(p, pick))
		: [...selection, pick];
}

export function placeAt(point: Pan, pan: Pan, node: { w: number; h: number }): Pan {
	return {
		x: Math.round(point.x - pan.x - node.w / 2),
		y: Math.round(point.y - pan.y - node.h / 2)
	};
}

export function snapToGrid(spot: Pan): Pan {
	return { x: Math.round(spot.x / GRID) * GRID + 0, y: Math.round(spot.y / GRID) * GRID + 0 };
}
