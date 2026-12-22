import type { FactoryEntry, Unit } from '#lib/api/types';
import { edgesOf, type LineNode } from '#lib/work/flow';
import { SIZE, keyOf, portOf, type NodeKind, type Spot } from '#lib/work/layout';

export const BOX = { w: 144, h: 40 };
export const TRAVEL_MS = 900;

const GAP = 6;
const BOTTOM = 20;
const MAX_MS = 2400;
const SAMPLES = 16;

export interface Place {
	line: string;
	rank: number;
}

export interface Move {
	id: string;
	from: string | null;
	to: string;
}

export interface Stop {
	kind: NodeKind;
	id: string;
}

export interface Frame {
	translate: string;
	offset: number;
}

export function boxSpot(line: Spot, rank: number): Spot {
	return { x: line.x + (SIZE.line.w - BOX.w) / 2, y: line.y + SIZE.line.h + rank * (BOX.h + GAP) };
}

export function nodeHeight(count: number): number {
	return count === 0 ? SIZE.line.h : SIZE.line.h + count * (BOX.h + GAP) - GAP + BOTTOM;
}

export function placesOf(stations: { id: string; units: Unit[] }[]): Record<string, Place> {
	const places: Record<string, Place> = {};
	for (const station of stations) {
		[...station.units]
			.sort((a, b) => a.created_at.localeCompare(b.created_at))
			.forEach((unit, rank) => (places[unit.id] = { line: station.id, rank }));
	}
	return places;
}

export function movesOf(before: Record<string, Place> | null, after: Record<string, Place>): Move[] {
	if (!before) return [];
	return Object.entries(after)
		.filter(([id, place]) => before[id]?.line !== place.line)
		.map(([id, place]) => ({ id, from: before[id]?.line ?? null, to: place.line }));
}

export function routeOf(entries: FactoryEntry[], lines: LineNode[], from: string | null, to: string): Stop[] {
	const edges = edgesOf(entries, [], lines);
	const line = (id: string): Stop => ({ kind: 'line', id });
	if (from === null) {
		const feeding = edges.filter((e) => e.from.kind === 'entry' && e.to.id === to);
		return feeding.length === 1 ? [{ kind: 'entry', id: feeding[0].from.id }, line(to)] : [];
	}
	const paths = [[from]];
	const seen = new Set([from]);
	for (const path of paths) {
		const last = path[path.length - 1];
		if (last === to) return path.map(line);
		for (const edge of edges) {
			if (edge.from.id !== last || edge.from.kind !== 'line' || seen.has(edge.to.id)) continue;
			seen.add(edge.to.id);
			paths.push([...path, edge.to.id]);
		}
	}
	return [line(from), line(to)];
}

function centred(spot: Spot): Spot {
	return { x: spot.x - BOX.w / 2, y: spot.y - BOX.h / 2 };
}

function along(from: Spot, to: Spot): Spot[] {
	const dx = to.x - from.x;
	const handle = dx >= 0 ? dx / 2 : Math.min(-dx / 2, Math.max(24, Math.abs(to.y - from.y) / 2));
	const controls = [from, { x: from.x + handle, y: from.y }, { x: to.x - handle, y: to.y }, to];
	return Array.from({ length: SAMPLES + 1 }, (_, i) => {
		const t = i / SAMPLES;
		const u = 1 - t;
		const weights = [u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t];
		return {
			x: controls.reduce((sum, p, k) => sum + p.x * weights[k], 0),
			y: controls.reduce((sum, p, k) => sum + p.y * weights[k], 0)
		};
	});
}

export function waypoints(route: Stop[], spots: Record<string, Spot>, start: Spot | null, end: Spot): Spot[] {
	const links = route.slice(1).flatMap((stop, i) => {
		const origin = route[i];
		const out = portOf(origin.kind, spots[keyOf(origin.kind, origin.id)] ?? end, 'out');
		const into = portOf(stop.kind, spots[keyOf(stop.kind, stop.id)] ?? end, 'in');
		return along(out, into).map(centred);
	});
	return [...(start ? [start] : []), ...links, end];
}

export function travelFrames(points: Spot[], end: Spot): Frame[] {
	const lengths = [0];
	for (let i = 1; i < points.length; i++) {
		lengths.push(lengths[i - 1] + Math.hypot(points[i].x - points[i - 1].x, points[i].y - points[i - 1].y));
	}
	const total = lengths[lengths.length - 1] || 1;
	return points.map((point, i) => ({
		translate: `${Math.round(point.x - end.x)}px ${Math.round(point.y - end.y)}px`,
		offset: i === points.length - 1 ? 1 : lengths[i] / total
	}));
}

export function travelMs(stops: number): number {
	return Math.min(MAX_MS, (stops - 1) * TRAVEL_MS);
}
