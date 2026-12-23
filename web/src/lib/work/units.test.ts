import { describe, it, expect } from 'vitest';
import type { Factory, Unit, UnitRun, UnitState } from '#lib/api/types';
import type { Station } from './units';
import {
	attention,
	onFloor,
	canRelaunch, canReject,
	canTake,
	isWorking,
	stateLabel,
	stations,
	nextWorkerName,
	unitAfterRemoval,
	canContinue,
	allWorkLabel,
	workGroups
} from './units';

function unit(patch: Partial<Unit>): Unit {
	return {
		id: 'u',
		project_id: 'p1',
		title: 'Unit',
		request: '',
		branch: '',
		place: 'factory',
		holder: '',
		factory_id: 'f1',
		line_id: 'a1',
		node_id: '',
		state: 'in_progress',
		reason: '',
		created_by: 'someone',
		created_at: '2026-12-05T00:00:00Z',
		updated_at: '2026-12-05T00:00:00Z',
		...patch
	};
}

const factory: Factory = {
	id: 'f1',
	project_id: 'p1',
	name: 'Product',
	entries: null,
	exits: null,
	lines: [
		{ automation_id: 'a1', name: 'Development', kind: 'workflow' as const, body: '', harness: null, model: '', router: null, at: null, skills: [], next: [] },
		{ automation_id: 'a2', name: 'Review', kind: 'workflow' as const, body: '', harness: null, model: '', router: null, at: null, skills: [], next: [] }
	],
	created_by: 'someone',
	created_at: '2026-12-05T00:00:00Z',
	updated_at: '2026-12-05T00:00:00Z'
};

describe('canTake', () => {
	it.each<[UnitState, boolean]>([
		['in_progress', false],
		['waiting', true],
		['stalled', true],
		['rejected', true],
		['done', false]
	])('in a factory, state %s -> %s', (state, expected) => {
		expect(canTake(unit({ state }))).toBe(expected);
	});

	it('is false on a workbench', () => {
		expect(canTake(unit({ place: 'workbench', state: '' }))).toBe(false);
	});
});

describe('canReject', () => {
	it.each<[UnitState, boolean]>([
		['in_progress', true],
		['waiting', false],
		['stalled', false],
		['rejected', false],
		['done', false]
	])('in a factory, state %s -> %s', (state, expected) => {
		expect(canReject(unit({ state }))).toBe(expected);
	});

	it('is false on a workbench', () => {
		expect(canReject(unit({ place: 'workbench', state: '' }))).toBe(false);
	});
});

describe('stateLabel', () => {
	it.each<[UnitState, string]>([
		['', ''],
		['in_progress', 'In progress'],
		['waiting', 'Waiting for a person'],
		['stalled', 'Stalled'],
		['rejected', 'Rejected'],
		['done', 'Done']
	])('%s -> %s', (state, expected) => {
		expect(stateLabel(state)).toBe(expected);
	});
});

describe('units that need a person', () => {
	const units = [
		unit({ id: 'run', line_id: 'a1', state: 'in_progress', updated_at: '1' }),
		unit({ id: 'late', line_id: 'a1', state: 'stalled', updated_at: '3' }),
		unit({ id: 'early', line_id: 'a2', state: 'waiting', updated_at: '2' }),
		unit({ id: 'no', line_id: 'a2', state: 'rejected', updated_at: '1' }),
		unit({ id: 'end', line_id: 'a2', state: 'done', updated_at: '1' })
	];
	const floor = [{ id: 'a1', units: units.slice(0, 2) }, { id: 'a2', units: units.slice(2) }] as Station[];

	it('leave their line', () => {
		expect(onFloor(floor).map((s) => s.units.map((u) => u.id))).toEqual([['run'], ['no', 'end']]);
	});

	it('are listed, the longest waiting first', () => {
		expect(attention(floor.flatMap((s) => s.units)).map((u) => u.id)).toEqual(['early', 'late']);
	});
});

describe('stations', () => {
	const units = [
		unit({ id: '1', line_id: 'a1', state: 'in_progress' }),
		unit({ id: '2', line_id: 'a2', state: 'waiting' }),
		unit({ id: '3', line_id: 'a2', state: 'done' }),
		unit({ id: '4', factory_id: 'other', line_id: 'a1' }),
		unit({ id: '5', place: 'workbench', factory_id: '', line_id: '', state: '' })
	];

	it('lists the lines in order and no other station', () => {
		expect(stations(factory, units).map((s) => s.name)).toEqual(['Development', 'Review']);
	});

	it('keeps each unit under its line, finished ones included', () => {
		expect(stations(factory, units).map((s) => s.units.map((u) => u.id))).toEqual([
			['1'],
			['2', '3']
		]);
	});

	it('carries the skills of each line', () => {
		const skill = { id: 's1', name: 'pr-review', description: 'Review.' };
		const withSkills: Factory = {
			...factory,
			entries: null,
			exits: null,
			lines: [
				{ automation_id: 'a1', name: 'Development', kind: 'workflow' as const, body: '', harness: null, model: '', router: null, at: null, next: [], skills: [skill] },
				{ automation_id: 'a2', name: 'Review', kind: 'workflow' as const, body: '', harness: null, model: '', router: null, at: null, next: [], skills: null }
			]
		};
		expect(stations(withSkills, units).map((s) => s.skills)).toEqual([[skill], []]);
	});

	it('accepts a factory without lines', () => {
		expect(stations({ ...factory, lines: null }, units).map((s) => s.name)).toEqual([]);
	});
});

describe('nextWorkerName', () => {
	it.each([
		[[], 'Worker 1'],
		[['Worker 1'], 'Worker 2'],
		[['Worker 1', 'Worker 2'], 'Worker 3'],
		[['Worker 2'], 'Worker 3'],
		[['Worker 1', 'Worker 7', 'Fix cart'], 'Worker 8'],
		[['worker 4', 'Worker x', 'Worker 03'], 'Worker 4'],
		[['Fix cart'], 'Worker 1']
	])('%j gives %s', (titles, expected) => {
		expect(nextWorkerName(titles.map((title) => unit({ title })))).toBe(expected);
	});
});

describe('unitAfterRemoval', () => {
	const ids = (...names: string[]) => names.map((id) => unit({ id }));

	it.each([
		['keeps another selection', ids('a', 'b', 'c'), 'b', 'c', 'c'],
		['moves to the one below', ids('a', 'b', 'c'), 'b', 'b', 'c'],
		['moves up from the last', ids('a', 'b', 'c'), 'c', 'c', 'b'],
		['leaves none when it was the only one', ids('a'), 'a', 'a', null],
		['leaves none when nothing was selected and the list is empty', ids('a'), 'a', null, null]
	])('%s', (_name, units, removed, selected, expected) => {
		expect(unitAfterRemoval(units, removed, selected)).toBe(expected);
	});

	it('keeps no selection when none was made and others remain', () => {
		expect(unitAfterRemoval(ids('a', 'b'), 'a', null)).toBeNull();
	});
});

describe('isWorking', () => {
	const station = (kind: Station['kind'], units: Unit[]): Station => ({
		id: 'a1',
		name: 'Triage',
		kind,
		skills: [],
		next: [],
		router: null,
		harness: null,
		model: '',
		units
	});

	it.each([
		['an agent with a unit in progress', 'agent', [unit({})], true],
		['an agent with a unit waiting for a person', 'agent', [unit({ state: 'waiting' })], false],
		['an agent with a finished unit and one in progress', 'agent', [unit({ state: 'done' }), unit({})], true],
		['an agent with nothing to do', 'agent', [], false],
		['a script with a unit in progress', 'script', [unit({})], false],
		['a workflow with a unit in progress', 'workflow', [unit({})], false]
	] as const)('is %s: %s', (_name, kind, units, expected) => {
		expect(isWorking(station(kind, [...units]))).toBe(expected);
	});
});

describe('canRelaunch', () => {
	it.each([
		['factory', 'stalled', true],
		['factory', 'waiting', false],
		['factory', 'rejected', false],
		['factory', 'in_progress', false],
		['workbench', '', false]
	])('a %s unit in state %s: %s', (place, state, expected) => {
		expect(canRelaunch({ place, state } as never)).toBe(expected);
	});
});

describe('canContinue', () => {
	const line = (automation_id: string, next: string[], harness = 'claude_code') => ({
		automation_id,
		next,
		kind: 'agent',
		harness
	});
	const factories = [
		{ id: 'f1', lines: [line('code', ['test']), line('test', []), line('py', [], 'pydantic')] }
	] as unknown as Factory[];
	const unit = { place: 'factory', state: 'waiting', factory_id: 'f1', line_id: 'code' } as Unit;
	const run = { line_id: 'code', status: 'succeeded' } as UnitRun;

	it.each([
		['a finished line with a next one', unit, run, true],
		['a unit in progress', { ...unit, state: 'in_progress' } as Unit, run, false],
		['a unit on a workbench', { ...unit, place: 'workbench' } as Unit, run, false],
		['no run', unit, null, false],
		['a failed run', unit, { ...run, status: 'failed' } as UnitRun, false],
		['a run of another line', unit, { ...run, line_id: 'test' } as UnitRun, false],
		['the last line', { ...unit, line_id: 'test' } as Unit, { ...run, line_id: 'test' } as UnitRun, false]
	])('answers for %s', (_, of, latest, can) => {
		expect(canContinue(of, latest, factories)).toBe(can);
	});
});

describe('allWorkLabel', () => {
	it.each([
		[0, 'All work'],
		[1, 'All work, 1 needs attention'],
		[3, 'All work, 3 need attention']
	])('names %i units that need attention', (count, label) => {
		expect(allWorkLabel(count)).toBe(label);
	});
});

describe('canContinue to an exit', () => {
	const delivering = (fed: string[], harness = 'claude_code') =>
		[
			{
				id: 'f1',
				lines: [
					{ automation_id: 'a1', next: ['a2'] },
					{ automation_id: 'a2', next: [] }
				],
				exits: [{ kind: 'pull_request', harness, line_ids: fed }]
			}
		] as unknown as Factory[];
	const stopped = unit({ state: 'waiting', line_id: 'a2' });
	const ran = { status: 'succeeded', line_id: 'a2', exit_id: '' } as UnitRun;

	it.each([
		['the last line', delivering(['a2']), ran, true],
		['an earlier line', delivering(['a1']), ran, true],
		['no line', delivering([]), ran, false],
		['an exit that cannot run', delivering(['a2'], 'codex'), ran, false],
		['the delivery already run', delivering(['a2']), { ...ran, exit_id: 'x1' }, false]
	])('with an exit fed by %s', (_, factories, latest, can) => {
		expect(canContinue(stopped, latest, factories)).toBe(can);
	});
});

describe('workGroups', () => {
	const at = (day: number) => `2026-12-0${day}T00:00:00Z`;
	const all = [
		unit({ id: 'done', state: 'done', title: 'Dark mode' }),
		unit({ id: 'bench', place: 'workbench', state: '', title: 'Worker 1' }),
		unit({ id: 'new', state: 'waiting', created_at: at(2), updated_at: at(4) }),
		unit({ id: 'old', state: 'waiting', created_at: at(1), updated_at: at(3) }),
		unit({ id: 'refused', state: 'rejected' }),
		unit({ id: 'stuck', state: 'stalled' }),
		unit({ id: 'busy', state: 'in_progress', request: 'Add a DARK theme' })
	];
	const seen = (text: string) => workGroups(all, text).map((g) => [g.label, g.units.map((u) => u.id)]);

	it('groups by state, in the order asked, the longest waiting first where a person is needed', () => {
		expect(seen('')).toEqual([
			['In progress', ['busy']],
			['Stalled', ['stuck']],
			['Rejected', ['refused']],
			['Waiting for a person', ['old', 'new']],
			['Done', ['done']],
			['Workbench', ['bench']]
		]);
	});

	it('keeps only what the search finds in a title or a request, and no empty group', () => {
		expect(seen(' dark ')).toEqual([
			['In progress', ['busy']],
			['Done', ['done']]
		]);
	});

	it('lists the newest first where nothing is asked of a person', () => {
		const done = [
			unit({ id: 'first', state: 'done', created_at: at(1) }),
			unit({ id: 'second', state: 'done', created_at: at(2) })
		];
		expect(workGroups(done, '')[0].units.map((u) => u.id)).toEqual(['second', 'first']);
	});
});
