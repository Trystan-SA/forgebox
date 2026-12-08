import { describe, it, expect } from 'vitest';
import type { Factory, Handoff, Unit, UnitState } from '#lib/api/types';
import type { Station } from './units';
import {
	canReject,
	canTake,
	isWorking,
	lastTake,
	needsPerson,
	origin,
	stateLabel,
	stations,
	nextWorkerName,
	unitAfterRemoval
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

function handoff(patch: Partial<Handoff>): Handoff {
	return {
		id: 'h',
		unit_id: 'u',
		direction: 'take',
		user_id: 'someone',
		at: '2026-12-05T00:00:00Z',
		factory_id: 'f1',
		line_id: 'a2',
		node_id: '',
		state: 'rejected',
		reason: '',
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

describe('needsPerson', () => {
	it('counts the units a person can take', () => {
		const units = [
			unit({ id: '1', state: 'waiting' }),
			unit({ id: '2', state: 'in_progress' }),
			unit({ id: '3', state: 'rejected' }),
			unit({ id: '4', place: 'workbench', state: '' })
		];
		expect(needsPerson(units)).toBe(2);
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

describe('lastTake', () => {
	it('is the most recent take', () => {
		const history = [
			handoff({ id: 'h1', direction: 'take' }),
			handoff({ id: 'h2', direction: 'send' }),
			handoff({ id: 'h3', direction: 'take' }),
			handoff({ id: 'h4', direction: 'send' })
		];
		expect(lastTake(history)?.id).toBe('h3');
	});

	it.each([[null], [undefined], [[]], [[handoff({ direction: 'send' })]]])(
		'is null without a take',
		(history) => {
			expect(lastTake(history)).toBeNull();
		}
	);
});

describe('origin', () => {
	it.each<[Handoff | null, string]>([
		[null, ''],
		[handoff({ state: 'rejected', line_id: 'a2' }), 'Rejected on Review'],
		[handoff({ state: 'stalled', line_id: 'gone' }), 'Stalled'],
		[handoff({ state: '', line_id: 'a1' }), 'Development']
	])('%#', (take, expected) => {
		expect(origin(take, [factory])).toBe(expected);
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
