import { describe, expect, it } from 'vitest';
import { plain } from './flow';
import { SIZE } from './layout';
import { BOX, boxSpot, movesOf, nodeHeight, placesOf, routeOf, travelFrames, travelMs, waypoints } from './travel';

const entry = (id: string, line_id = '', detached = false) =>
	({ id, kind: 'manual', name: id, line_id, detached }) as never;
const station = (id: string, ...units: string[]) => ({
	id,
	units: units.map((u, i) => ({ id: u, created_at: `2026-01-0${i + 1}` })) as never
});
const spots = { 'entry:e1': { x: 0, y: 0 }, 'line:a': { x: 300, y: 100 }, 'line:b': { x: 600, y: 100 } };

describe('boxSpot', () => {
	it('stacks boxes inside their line', () => {
		const first = boxSpot({ x: 300, y: 100 }, 0);
		const second = boxSpot({ x: 300, y: 100 }, 1);
		expect(first.x + BOX.w / 2).toBe(300 + SIZE.line.w / 2);
		expect(first.y).toBe(100 + SIZE.line.h);
		expect(second.y - first.y).toBeGreaterThan(BOX.h);
	});
});

describe('nodeHeight', () => {
	it('keeps the size of an empty line', () => {
		expect(nodeHeight(0)).toBe(SIZE.line.h);
	});

	it.each([1, 2, 5])('holds %i boxes', (count) => {
		const last = boxSpot({ x: 0, y: 0 }, count - 1);
		expect(nodeHeight(count)).toBeGreaterThan(last.y + BOX.h);
	});
});

describe('placesOf', () => {
	it('gives each unit its line and rank, oldest first', () => {
		const places = placesOf([{ id: 'a', units: [{ id: 'new', created_at: '2' }, { id: 'old', created_at: '1' }] as never }]);
		expect(places).toEqual({ old: { line: 'a', rank: 0 }, new: { line: 'a', rank: 1 } });
	});
});

describe('movesOf', () => {
	const before = placesOf([station('a', 'u1'), station('b')]);

	it.each([
		['a unit changes line', [station('a'), station('b', 'u1')], [{ id: 'u1', from: 'a', to: 'b' }]],
		['nothing changes', [station('a', 'u1'), station('b')], []],
		['a unit leaves', [station('a'), station('b')], []],
		['a unit appears', [station('a', 'u1'), station('b', 'u2')], [{ id: 'u2', from: null, to: 'b' }]]
	])('%s', (_, after, moves) => {
		expect(movesOf(before, placesOf(after))).toEqual(moves);
	});

	it('moves nothing without an earlier picture', () => {
		expect(movesOf(null, before)).toEqual([]);
	});
});

describe('routeOf', () => {
	const lines = plain('a', 'b', 'c');

	it.each([
		['the next line', 'a', 'b', ['a', 'b']],
		['through the lines in between', 'a', 'c', ['a', 'b', 'c']],
		['straight when no link leads there', 'c', 'a', ['c', 'a']]
	])('goes to %s', (_, from, to, route) => {
		expect(routeOf([], lines, from, to)).toEqual(route.map((id) => ({ kind: 'line', id })));
	});

	it('comes from the only entry that feeds the line', () => {
		expect(routeOf([entry('e1', 'b')], lines, null, 'b')).toEqual([
			{ kind: 'entry', id: 'e1' },
			{ kind: 'line', id: 'b' }
		]);
	});

	it.each([
		['no entry', []],
		['two entries', [entry('e1', 'a'), entry('e2', 'a')]],
		['a disconnected entry', [entry('e1', 'a', true)]]
	])('has no route with %s', (_, entries) => {
		expect(routeOf(entries as never, lines, null, 'a')).toEqual([]);
	});
});

describe('travel', () => {
	const route = [
		{ kind: 'line', id: 'a' },
		{ kind: 'line', id: 'b' }
	] as const;
	const start = boxSpot(spots['line:a'], 0);
	const end = boxSpot(spots['line:b'], 0);
	const points = waypoints([...route], spots, start, end);

	it('starts at the old place, follows the link and ends at the new one', () => {
		expect(points[0]).toEqual(start);
		expect(points.at(-1)).toEqual(end);
		const port = { x: 300 + SIZE.line.w - BOX.w / 2, y: 100 + SIZE.line.h / 2 - BOX.h / 2 };
		expect(points).toContainEqual(port);
	});

	it('gives frames relative to the new place, evenly paced', () => {
		const frames = travelFrames(points, end);
		expect(frames[0]).toEqual({ translate: `${start.x - end.x}px ${start.y - end.y}px`, offset: 0 });
		expect(frames.at(-1)).toEqual({ translate: '0px 0px', offset: 1 });
		const offsets = frames.map((f) => f.offset);
		expect(offsets).toEqual([...offsets].sort((a, b) => a - b));
	});

	it.each([
		[2, 900],
		[3, 1800],
		[9, 2400]
	])('lasts by the number of links (%i nodes)', (nodes, ms) => {
		expect(travelMs(nodes)).toBe(ms);
	});
});
