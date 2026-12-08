import { describe, expect, it } from 'vitest';
import type { Automation } from '#lib/api/types';
import {
	KEEP_VISIBLE,
	KEY_STEP,
	choices,
	clampPan,
	keyDelta,
	canLink,
	categoriesFor,
	marqueeBox,
	marqueeHits,
	pickOfKey,
	toggled,
	panBy,
	placeAt,
	samePick,
	search,
	snapToGrid,
	sections,
	wheelDelta
} from './canvas';

const content = { width: 1000, height: 400 };
const view = { width: 800, height: 500 };

describe('clampPan', () => {
	it.each([
		[{ x: 0, y: 0 }, { x: 0, y: 0 }],
		[{ x: 5000, y: 5000 }, { x: view.width - KEEP_VISIBLE, y: view.height - KEEP_VISIBLE }],
		[{ x: -5000, y: -5000 }, { x: KEEP_VISIBLE - content.width, y: KEEP_VISIBLE - content.height }],
		[{ x: -300, y: 40 }, { x: -300, y: 40 }]
	])('keeps %j in reach as %j', (pan, expected) => {
		expect(clampPan(pan, content, view)).toEqual(expected);
	});
});

describe('clampPan with content left of the origin', () => {
	const origin = { x: -400, y: -100 };
	const content = { width: 1000, height: 600 };
	const view = { width: 800, height: 500 };

	it.each([
		[{ x: 0, y: 0 }, { x: 0, y: 0 }],
		[{ x: 5000, y: 5000 }, { x: view.width - KEEP_VISIBLE + 400, y: view.height - KEEP_VISIBLE + 100 }],
		[{ x: -5000, y: -5000 }, { x: KEEP_VISIBLE + 400 - content.width, y: KEEP_VISIBLE + 100 - content.height }]
	])('keeps %j at %j', (pan, expected) => {
		expect(clampPan(pan, content, view, origin)).toEqual(expected);
	});
});

describe('panBy', () => {
	it('moves then clamps', () => {
		expect(panBy({ x: 10, y: 10 }, 5, -5, content, view)).toEqual({ x: 15, y: 5 });
		expect(panBy({ x: 0, y: 0 }, 9999, 0, content, view).x).toBe(view.width - KEEP_VISIBLE);
	});
});

describe('wheelDelta', () => {
	const wheel = { deltaX: 0, deltaY: 0, deltaMode: 0, shiftKey: false };

	it.each([
		[{ deltaY: 40 }, { x: -0, y: -40 }],
		[{ deltaX: 12, deltaY: 40 }, { x: -12, y: -40 }],
		[{ deltaY: 3, deltaMode: 1 }, { x: -0, y: -48 }],
		[{ deltaY: 1, deltaMode: 2 }, { x: -0, y: -400 }],
		[{ deltaY: 40, shiftKey: true }, { x: -40, y: 0 }],
		[{ deltaX: 20, deltaY: 40, shiftKey: true }, { x: -20, y: -40 }]
	])('turns %j into %j', (change, expected) => {
		expect(wheelDelta({ ...wheel, ...change })).toEqual(expected);
	});
});

describe('keyDelta', () => {
	it.each([
		['ArrowLeft', { x: KEY_STEP, y: 0 }],
		['ArrowRight', { x: -KEY_STEP, y: 0 }],
		['ArrowUp', { x: 0, y: KEY_STEP }],
		['ArrowDown', { x: 0, y: -KEY_STEP }],
		['a', null]
	])('maps %s', (key, expected) => {
		expect(keyDelta(key)).toEqual(expected);
	});
});

describe('choices', () => {
	it('groups entry kinds as Input, workflows left as Agent, then exit kinds as Output', () => {
		const list = choices([{ id: 'a9', name: 'Ship' } as Automation]);
		expect(list.map((c) => `${c.group}: ${c.label}`)).toEqual([
			'Input: Manual',
			'Input: GitHub',
			'Input: Linear',
			'Input: Notion',
			'Input: Sentry',
			'Agent: AI agent',
			'Agent: Script',
			'Agent: Router',
			'Agent: Ship',
			'Output: Send a message',
			'Output: Merge',
			'Output: Open a pull request'
		]);
		expect(list[1].addition).toEqual({ kind: 'entry', entry: 'github' });
		expect(list[5].addition).toEqual({ kind: 'agent' });
		expect(list[6].addition).toEqual({ kind: 'script' });
		expect(list[7].addition).toEqual({ kind: 'router' });
		expect(list[8].addition).toEqual({ kind: 'line', automation: { id: 'a9', name: 'Ship' } });
		expect(list[11].addition).toEqual({ kind: 'exit', exit: 'pull_request' });
	});

	it('keeps the AI agent, the script and the router when no workflow is left', () => {
		expect(choices([]).filter((c) => c.group === 'Agent').map((c) => c.label)).toEqual([
			'AI agent',
			'Script',
			'Router'
		]);
		expect(choices([])).toHaveLength(11);
	});
});

describe('sections', () => {
	it('keeps the three categories in order, with their own items', () => {
		const list = sections(choices([{ id: 'a9', name: 'Ship' } as Automation]));
		expect(list.map((s) => [s.name, s.items.length])).toEqual([
			['Input', 5],
			['Agent', 4],
			['Output', 3]
		]);
	});

	it('leaves out a category with nothing in it', () => {
		expect(sections(choices([])).map((s) => s.name)).toEqual(['Input', 'Agent', 'Output']);
		expect(sections([]).map((s) => s.name)).toEqual([]);
	});
});

describe('search', () => {
	const list = choices([{ id: 'a9', name: 'Code review' } as Automation]);

	it.each([
		['', []],
		['   ', []],
		['git', ['GitHub']],
		['MERGE', ['Merge']],
		['review', ['Code review']],
		['pull', ['Open a pull request']],
		['output', ['Send a message', 'Merge', 'Open a pull request']],
		['script', ['Script']],
		['rout', ['Router']],
		['zzz', []]
	])('finds %j as %j', (query, labels) => {
		expect(search(list, query).map((c) => c.label)).toEqual(labels);
	});
});

describe('samePick', () => {
	it.each([
		[{ kind: 'entry', id: 'a' }, { kind: 'entry', id: 'a' }, true],
		[{ kind: 'entry', id: 'a' }, { kind: 'line', id: 'a' }, false],
		[{ kind: 'line', id: 'a' }, { kind: 'line', id: 'b' }, false],
		[null, { kind: 'line', id: 'a' }, false],
		[null, null, false]
	] as const)('compares %j and %j as %s', (a, b, same) => {
		expect(samePick(a as never, b as never)).toBe(same);
	});
});

describe('categoriesFor', () => {
	it.each([
		['entry', 'out', ['Agent']],
		['line', 'out', ['Agent', 'Output']],
		['line', 'in', ['Input']],
		['exit', 'in', ['Agent']],
		['entry', 'in', []],
		['exit', 'out', []]
	] as const)('offers %s %s as %j', (kind, side, expected) => {
		expect(categoriesFor(kind, side)).toEqual(expected);
	});
});

describe('canLink', () => {
	it.each([
		[['entry', 'out'], ['line', 'in'], true],
		[['line', 'in'], ['entry', 'out'], true],
		[['line', 'out'], ['exit', 'in'], true],
		[['exit', 'in'], ['line', 'out'], true],
		[['entry', 'out'], ['exit', 'in'], false],
		[['line', 'out'], ['line', 'in'], true],
		[['line', 'in'], ['line', 'out'], true],
		[['line', 'out'], ['line', 'out'], false],
		[['line', 'in'], ['line', 'in'], false],
		[['entry', 'out'], ['line', 'out'], false],
		[['line', 'in'], ['exit', 'in'], false]
	] as const)('links %j to %j: %s', (a, b, expected) => {
		expect(canLink({ kind: a[0], side: a[1] }, { kind: b[0], side: b[1] })).toBe(expected);
	});
});

describe('marquee', () => {
	const nodes = [
		{ key: 'entry:e1', rect: { x: 0, y: 0, w: 100, h: 40 } },
		{ key: 'line:a1', rect: { x: 300, y: 0, w: 100, h: 40 } },
		{ key: 'exit:x:1', rect: { x: 0, y: 500, w: 100, h: 40 } }
	];

	it('draws the box between two corners whichever way it is dragged', () => {
		expect(marqueeBox({ x: 50, y: 60 }, { x: 10, y: 20 })).toEqual({ x: 10, y: 20, w: 40, h: 40 });
	});

	it.each([
		['one node', { x: -10, y: -10, w: 50, h: 50 }, ['entry:e1']],
		['two nodes', { x: -10, y: -10, w: 500, h: 50 }, ['entry:e1', 'line:a1']],
		['a node touched by an edge', { x: 99, y: 39, w: 5, h: 5 }, ['entry:e1']],
		['nothing', { x: 150, y: 100, w: 50, h: 50 }, []]
	])('selects %s', (_name, box, keys) => {
		expect(marqueeHits(nodes, { x: 0, y: 0 }, box).map((p) => `${p.kind}:${p.id}`)).toEqual(keys);
	});

	it('follows the pan of the canvas', () => {
		const hits = marqueeHits(nodes, { x: 300, y: 0 }, { x: 590, y: 0, w: 30, h: 30 });
		expect(hits).toEqual([{ kind: 'line', id: 'a1' }]);
	});

	it('keeps colons inside an id', () => {
		expect(pickOfKey('exit:x:1')).toEqual({ kind: 'exit', id: 'x:1' });
	});
});

describe('toggled', () => {
	it('adds a node that is not selected and removes one that is', () => {
		const a = { kind: 'entry', id: 'e1' } as const;
		const b = { kind: 'line', id: 'a1' } as const;
		expect(toggled([a], b)).toEqual([a, b]);
		expect(toggled([a, b], a)).toEqual([b]);
	});
});

describe('placeAt', () => {
	const node = { w: 192, h: 56 };

	it.each([
		['centres the node on the point', { x: 400, y: 250 }, { x: 0, y: 0 }, { x: 304, y: 222 }],
		['follows a view moved to the left', { x: 400, y: 250 }, { x: -100, y: 0 }, { x: 404, y: 222 }],
		['follows a view moved down', { x: 400, y: 250 }, { x: 0, y: 40 }, { x: 304, y: 182 }],
		['works left of the origin', { x: 10, y: 10 }, { x: 0, y: 0 }, { x: -86, y: -18 }],
		['rounds to whole pixels', { x: 100.4, y: 100.6 }, { x: 0, y: 0 }, { x: 4, y: 73 }]
	])('%s', (_name, point, pan, expected) => {
		expect(placeAt(point, pan, node)).toEqual(expected);
	});
});

describe('snapToGrid', () => {
	it.each([
		['keeps a point on the grid', { x: 48, y: 72 }, { x: 48, y: 72 }],
		['rounds down below the middle', { x: 35, y: 11 }, { x: 24, y: 0 }],
		['rounds up from the middle', { x: 36, y: 12 }, { x: 48, y: 24 }],
		['snaps negative coordinates', { x: -13, y: -37 }, { x: -24, y: -48 }],
		['never returns negative zero', { x: -5, y: 5 }, { x: 0, y: 0 }]
	])('%s', (_name, point, expected) => {
		const snapped = snapToGrid(point);
		expect(snapped.x + 0).toBe(expected.x);
		expect(snapped.y + 0).toBe(expected.y);
	});
});
