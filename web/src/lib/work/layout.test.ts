import { describe, expect, it } from 'vitest';
import type { FactoryEntry, FactoryExit, FactoryLine } from '#lib/api/types';
import { SIZE, TOOLBAR, boundsOf, pathBetween, portOf, clampSpot, extent, home, keyOf, layoutOf, linkPath, rectOf } from './layout';

const line = (id: string, at: FactoryLine['at'] = null): FactoryLine => ({
	automation_id: id,
	name: id,
	kind: 'workflow',
	body: '',
	harness: null, model: '', router: null,
	at,
	skills: []
});
const entry = (id: string, line_id = '', at: FactoryEntry['at'] = null): FactoryEntry => ({
	id,
	kind: 'manual',
	name: id,
	line_id,
	detached: false,
	form: null,
	at
});
const exit = (id: string, line_id = '', at: FactoryExit['at'] = null): FactoryExit => ({
	id,
	kind: 'merge',
	name: id,
	line_id,
	detached: false,
	harness: null,
	model: '',
	at
});

describe('layoutOf', () => {
	it('puts each entry left of and above the line it feeds, and each exit right of the line that feeds it', () => {
		const spots = layoutOf(
			[entry('e1'), entry('e2', 'a2')],
			[exit('x1', 'a1')],
			[line('a1'), line('a2')]
		);
		const a1 = spots[keyOf('line', 'a1')];
		const a2 = spots[keyOf('line', 'a2')];
		expect(a1.y).toBe(a2.y);
		expect(spots[keyOf('entry', 'e1')].x + SIZE.entry.w).toBeLessThanOrEqual(a1.x);
		expect(spots[keyOf('entry', 'e1')].y + SIZE.entry.h).toBeLessThanOrEqual(a1.y);
		expect(spots[keyOf('entry', 'e2')].x + SIZE.entry.w).toBeLessThanOrEqual(a2.x);
		expect(spots[keyOf('exit', 'x1')].x).toBeGreaterThanOrEqual(a1.x + SIZE.line.w);
		expect(spots[keyOf('exit', 'x1')].x + SIZE.exit.w).toBeLessThanOrEqual(a2.x);
	});

	it('does not overlap two nodes of the default layout', () => {
		const spots = layoutOf(
			[entry('e1'), entry('e2'), entry('e3', 'a2')],
			[exit('x1'), exit('x2', 'a1')],
			[line('a1'), line('a2')]
		);
		const rects = Object.entries(spots).map(([key, spot]) =>
			rectOf(key.split(':')[0] as 'entry' | 'line' | 'exit', spot)
		);
		for (const [i, a] of rects.entries()) {
			for (const b of rects.slice(i + 1)) {
				const apart =
					a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
				expect(apart).toBe(true);
			}
		}
	});

	it('feeds the last line when an exit names none', () => {
		const spots = layoutOf([], [exit('x1')], [line('a1'), line('a2')]);
		expect(spots[keyOf('exit', 'x1')].x).toBeGreaterThan(spots[keyOf('line', 'a2')].x);
	});

	it('keeps the place a node was given and leaves the others to the default', () => {
		const spots = layoutOf(
			[entry('e1', '', { x: 500, y: 400 })],
			[exit('x1')],
			[line('a1', { x: 10, y: 20 })]
		);
		expect(spots[keyOf('entry', 'e1')]).toEqual({ x: 500, y: 400 });
		expect(spots[keyOf('line', 'a1')]).toEqual({ x: 10, y: 20 });
		expect(spots[keyOf('exit', 'x1')].x).toBeGreaterThan(0);
	});

	it('stacks entries and exits when there is no line', () => {
		const spots = layoutOf([entry('e1'), entry('e2')], [exit('x1')], []);
		expect(spots[keyOf('entry', 'e2')].y).toBeGreaterThan(spots[keyOf('entry', 'e1')].y);
		expect(spots[keyOf('exit', 'x1')].x).toBeGreaterThan(spots[keyOf('entry', 'e1')].x);
	});

	it('sends an entry whose line is gone to the first line', () => {
		const spots = layoutOf([entry('e1', 'gone')], [], [line('a1'), line('a2')]);
		expect(spots[keyOf('entry', 'e1')].x).toBeLessThan(spots[keyOf('line', 'a1')].x);
	});
});

describe('clampSpot', () => {
	it.each([
		[{ x: -30, y: 12.6 }, { x: -30, y: 13 }],
		[{ x: 300, y: 40 }, { x: 300, y: 40 }],
		[{ x: 999999, y: -999999 }, { x: 100000, y: -100000 }]
	])('moves %j to %j', (given, expected) => {
		expect(clampSpot(given)).toEqual(expected);
	});
});

describe('extent', () => {
	it('covers the farthest node with room around it', () => {
		const size = extent({ [keyOf('line', 'a')]: { x: 1000, y: 500 } });
		expect(size.width).toBeGreaterThan(1000 + SIZE.line.w);
		expect(size.height).toBeGreaterThan(500 + SIZE.line.h);
	});
});

describe('ports and links', () => {
	it.each([
		['out', { x: 192, y: 28 }],
		['in', { x: 0, y: 28 }]
	] as const)('puts the %s port of a line on its %s side', (side, expected) => {
		expect(portOf('line', { x: 0, y: 0 }, side)).toEqual(expected);
	});

	it('draws a link from the out port of the first node to the in port of the second', () => {
		const path = linkPath(rectOf('line', { x: 0, y: 0 }), rectOf('line', { x: 400, y: 100 }));
		expect(path.startsWith('M192 28 ')).toBe(true);
		expect(path.endsWith('400 128')).toBe(true);
	});

	it('still draws a link when the target is left of the source', () => {
		const path = pathBetween({ x: 500, y: 0 }, { x: 100, y: 0 });
		expect(path).toBe('M500 0 C700 0 -100 0 100 0');
	});
});

describe('boundsOf and home', () => {
	it('starts at the origin when every node is on the positive side', () => {
		const spots = { [keyOf('line', 'a')]: { x: 100, y: 50 } };
		expect(boundsOf(spots).origin).toEqual({ x: 0, y: 0 });
		expect(home(spots)).toEqual({ x: 0, y: TOOLBAR });
	});

	it('reaches the nodes placed left of or above the origin', () => {
		const spots = {
			[keyOf('line', 'a')]: { x: -400, y: -100 },
			[keyOf('exit', 'b')]: { x: 300, y: 200 }
		};
		const bounds = boundsOf(spots);
		expect(bounds.origin).toEqual({ x: -400, y: -100 });
		expect(bounds.size.width).toBeGreaterThan(700 + SIZE.exit.w);
		expect(home(spots)).toEqual({ x: 432, y: 132 + TOOLBAR });
	});
});
