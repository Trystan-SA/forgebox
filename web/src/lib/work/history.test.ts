import { describe, expect, it } from 'vitest';
import type { Factory, Unit, UnitRecord, UnitRun } from '#lib/api/types';
import { openedPull, replayLabel, defaultTarget, numberedRuns, runRecords, sendTargets, sourceLink, unitHref, whereLabel, replayable, sendable } from '#lib/work/history';

const factories = [{ id: 'f1', name: 'Product' }] as Factory[];
const unit = (patch: Partial<Unit>) => ({ id: 'u1', factory_id: '', ...patch }) as Unit;

describe('where a unit is', () => {
	it.each([
		[unit({ place: 'workbench' }), 'Workbench', 'Open worker', '/workbench?unit=u1'],
		[unit({ place: 'factory', factory_id: 'f1' }), 'Product', 'Open factory', '/factory?factory=f1'],
		[unit({ place: 'factory', factory_id: 'gone' }), 'Factory', 'Open factory', '/factory?factory=gone']
	])('places a unit', (given, where, label, href) => {
		expect(whereLabel(given, factories)).toBe(where);
		expect(sourceLink(given)).toEqual({ label, href });
		expect(unitHref(given)).toBe('/work?unit=u1');
	});
});

describe('sending back to a factory', () => {
	const agent = { kind: 'agent', harness: 'claude_code' };
	const all = [
		{
			id: 'f1',
			name: 'Product',
			lines: [
				{ ...agent, automation_id: 'l1', name: 'Develop' },
				{ kind: 'script', harness: null, automation_id: 'l2', name: 'Lint' },
				{ ...agent, automation_id: 'l3', name: 'Review' }
			]
		}
	] as unknown as Factory[];

	it('offers only the lines that run', () => {
		expect(sendTargets(all).map((t) => [t.key, t.label])).toEqual([
			['f1/l1', 'Product · Develop'],
			['f1/l3', 'Product · Review']
		]);
	});

	it.each([
		['the line it was last on', [{ factory_id: 'f1', line_id: 'l3' }], 'f1/l3'],
		['the first line without history', [], 'f1/l1'],
		['the first line when that line is gone', [{ factory_id: 'f1', line_id: 'gone' }], 'f1/l1']
	])('preselects %s', (_, history, key) => {
		expect(defaultTarget(sendTargets(all), history)).toBe(key);
	});

	it('preselects nothing without a line', () => {
		expect(defaultTarget([], [])).toBe('');
	});
});

describe('one run at a time', () => {
	const at = (minute: number) => `2026-12-23T10:${String(minute).padStart(2, '0')}:00Z`;
	const record = (id: string, minute: number, kind: string, to_state = '') =>
		({ id, at: at(minute), kind, to_state }) as UnitRecord;
	const records = [
		record('received', 0, 'received'),
		record('step1', 2, 'thought'),
		record('stalled', 3, 'state', 'stalled'),
		record('taken', 4, 'taken'),
		record('sent', 5, 'sent'),
		record('step2', 7, 'thought'),
		record('relaunch', 8, 'state', 'in_progress'),
		record('step3', 10, 'thought')
	];
	const runs = [1, 6, 9].map((minute, i) => ({ id: `r${i + 1}`, started_at: at(minute) }) as UnitRun);

	it.each([
		['r1', ['received', 'step1', 'stalled', 'taken']],
		['r2', ['sent', 'step2']],
		['r3', ['relaunch', 'step3']]
	])('keeps the steps of %s', (id, kept) => {
		expect(runRecords(records, runs, id).map((r) => r.id)).toEqual(kept);
	});

	it('keeps everything without a run', () => {
		expect(runRecords(records, [], '')).toEqual(records);
	});
});

describe('the list of runs', () => {
	it('is newest first and numbered from the first run', () => {
		const runs = [{ id: 'a' }, { id: 'b' }] as UnitRun[];
		expect(numberedRuns(runs).map((r) => [r.run.id, r.n])).toEqual([
			['b', 2],
			['a', 1]
		]);
	});
});

describe('replayable and sendable', () => {
	const unit = (state: string, place: string) => ({ state, place }) as Unit;
	const target = { key: 'a', factoryId: 'f', lineId: 'l', label: 'L' };

	it.each([
		['in_progress', 1, false],
		['stalled', 0, false],
		['stalled', 1, true]
	])('replays a %s unit with %i runs: %s', (state, runs, expected) => {
		expect(replayable(unit(state, 'factory'), runs)).toBe(expected);
	});

	it.each([
		['factory', 0, 2, false],
		['workbench', 0, 0, true],
		['workbench', 1, 1, false],
		['workbench', 1, 2, true]
	])('offers a send from the %s with %i runs and %i lines: %s', (place, runs, lines, expected) => {
		expect(sendable(unit('', place), runs, Array(lines).fill(target))).toBe(expected);
	});
});

describe('openedPull', () => {
	it.each([
		['Pull request opened: https://github.com/a/b/pull/7', 'https://github.com/a/b/pull/7'],
		['Pull request opened: javascript:alert(1)', null],
		['The last line has finished', null]
	])('reads the address in %s', (reason, address) => {
		expect(openedPull(reason)).toBe(address);
	});
});

describe('replayLabel', () => {
	it.each([
		['factory', 'Replay node qa'],
		['workbench', 'Replay node qa (stops the worker)']
	] as const)('names the node from a %s', (place, label) => {
		expect(replayLabel({ line_name: 'qa' }, place)).toBe(label);
	});
});
