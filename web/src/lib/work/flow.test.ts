import { describe, expect, it } from 'vitest';
import type { FactoryEntry, FactoryExit } from '#lib/api/types';
import type { Router } from '#lib/api/types';
import { edgesOf, flowOf, plain, reasonLabel, type LineNode } from './flow';

const entry = (id: string, line_id = ''): FactoryEntry => ({ id, kind: 'manual', name: id, line_id, detached: false, form: null, at: null });
const exit = (id: string, line_id = ''): FactoryExit => ({ id, kind: 'merge', name: id, line_id, detached: false, harness: null, model: '', at: null });

describe('flowOf with exits fed by a chosen line', () => {
	it('lets a middle line deliver on its own', () => {
		const flow = flowOf([entry('e1')], [exit('x1', 'a1')], plain('a1', 'a2'));
		expect(flow.lines.a1.active).toBe(true);
		expect(flow.lines.a2).toEqual({ active: false, reason: 'no-output' });
		expect(flow.exits.x1.active).toBe(true);
	});

	it('leaves an exit idle when the line that feeds it gets nothing', () => {
		const flow = flowOf([entry('e1', 'a2')], [exit('x1', 'a1')], plain('a1', 'a2'));
		expect(flow.exits.x1).toEqual({ active: false, reason: 'no-input' });
	});

	it('falls back to the last line when the named line is gone', () => {
		const flow = flowOf([entry('e1')], [exit('x1', 'gone')], plain('a1', 'a2'));
		expect(flow.exits.x1.active).toBe(true);
	});
});

describe('flowOf', () => {
	it('activates everything on a complete chain', () => {
		const flow = flowOf([entry('e1')], [exit('x1')], plain('a1', 'a2'));
		expect(flow.entries.e1.active).toBe(true);
		expect(flow.lines.a1.active).toBe(true);
		expect(flow.lines.a2.active).toBe(true);
		expect(flow.exits.x1.active).toBe(true);
	});

	it.each([
		['no entry', [], [exit('x1')], 'no-input'],
		['no exit', [entry('e1')], [], 'no-output']
	] as const)('leaves every line idle with %s', (_name, entries, exits, reason) => {
		const flow = flowOf([...entries], [...exits], plain('a1', 'a2'));
		expect(Object.values(flow.lines).map((s) => [s.active, s.reason])).toEqual([
			[false, reason],
			[false, reason]
		]);
	});

	it('lets an entry feed a later line while the earlier one stays idle', () => {
		const flow = flowOf([entry('e1', 'a2')], [exit('x1')], plain('a1', 'a2'));
		expect(flow.lines.a1).toEqual({ active: false, reason: 'no-input' });
		expect(flow.lines.a2.active).toBe(true);
		expect(flow.entries.e1.active).toBe(true);
	});

	it('marks entries and exits that lead nowhere', () => {
		const flow = flowOf([entry('e1')], [exit('x1')], plain());
		expect(flow.entries.e1).toEqual({ active: false, reason: 'no-agent' });
		expect(flow.exits.x1).toEqual({ active: false, reason: 'no-agent' });
	});

	it('marks an entry idle when its line has no output', () => {
		const flow = flowOf([entry('e1')], [], plain('a1'));
		expect(flow.entries.e1).toEqual({ active: false, reason: 'no-output' });
	});

	it('marks an exit idle when nothing reaches the last line', () => {
		const flow = flowOf([], [exit('x1')], plain('a1'));
		expect(flow.exits.x1).toEqual({ active: false, reason: 'no-input' });
	});

	it.each([
		['no-input', 'No input'],
		['no-output', 'No output'],
		['no-agent', 'No agent'],
		[null, '']
	] as const)('words %s as "%s"', (reason, label) => {
		expect(reasonLabel(reason)).toBe(label);
	});
});

const router = (to: string[], otherwise: string[] = []): Router => ({
	mode: 'json',
	otherwise,
	routes: [
		{
			name: 'bug',
			when: '',
			condition: { path: 'kind', op: 'equals', value: 'bug' },
			to,
			keep: []
		}
	]
});

function routed(...nodes: [string, Router | null][]): LineNode[] {
	return nodes.map(([id, r]) => ({ id, router: r }));
}

describe('a router in the chain', () => {
	it('hands the unit to its targets and not to the next line', () => {
		const lines = routed(['a1', null], ['r', router(['a3'])], ['a2', null], ['a3', null]);
		const flow = flowOf([entry('e1')], [exit('x1', 'a3')], lines);
		expect(flow.lines.r.active).toBe(true);
		expect(flow.lines.a3.active).toBe(true);
		expect(flow.lines.a2).toEqual({ active: false, reason: 'no-input' });
		expect(flow.exits.x1.active).toBe(true);
	});

	it('lets a second route reach a line that delivers elsewhere', () => {
		const lines = routed(['r', router(['a1'], ['a2'])], ['a1', null], ['a2', null]);
		const flow = flowOf([entry('e1')], [exit('x1', 'a2')], lines);
		expect(flow.lines.a1).toEqual({ active: true, reason: null });
		expect(flow.lines.r.active).toBe(true);
	});

	it('is idle with no output when its routes lead nowhere', () => {
		const lines = routed(['a1', null], ['r', { mode: 'json', routes: [], otherwise: [] }]);
		const flow = flowOf([entry('e1')], [exit('x1', 'a1')], lines);
		expect(flow.lines.r).toEqual({ active: false, reason: 'no-output' });
		expect(flow.lines.a1.active).toBe(true);
	});

	it('draws a labelled link per target and none to the next line', () => {
		const lines = routed(['r', router(['a1', 'gone'], ['a2'])], ['a1', null], ['a2', null]);
		const edges = edgesOf([], [], lines);
		expect(edges.map((e) => [e.type, e.from.id, e.to.id, e.label])).toEqual([
			['route', 'r', 'a1', 'bug'],
			['route', 'r', 'a2', 'Otherwise'],
			['chain', 'a1', 'a2', '']
		]);
	});

	it('names the route of a route link, empty for otherwise, and none for the others', () => {
		const lines = routed(['r', router(['a1'], ['a2'])], ['a1', null], ['a2', null]);
		expect(edgesOf([entry('e1')], [exit('x1')], lines).map((e) => [e.type, e.route])).toEqual([
			['route', 'bug'],
			['route', ''],
			['chain', null],
			['io', null],
			['io', null]
		]);
	});

	it('draws no link for a disconnected entry or exit, and says what it lacks', () => {
		const lines = plain('a1', 'a2');
		const loose = { ...entry('e1'), detached: true };
		const looseExit = { ...exit('x1'), detached: true };
		expect(edgesOf([loose], [looseExit], lines).map((e) => e.key)).toEqual(['chain:a2']);
		const flow = flowOf([loose, entry('e2')], [looseExit], lines);
		expect(flow.entries.e1).toEqual({ active: false, reason: 'no-output' });
		expect(flow.exits.x1).toEqual({ active: false, reason: 'no-input' });
	});

	it('ends a loop of routes without hanging', () => {
		const lines = routed(['a1', router(['a2'])], ['a2', router(['a1'])]);
		const flow = flowOf([entry('e1')], [exit('x1', 'a2')], lines);
		expect(flow.lines.a1.active).toBe(true);
	});
});
