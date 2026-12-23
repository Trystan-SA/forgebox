import { describe, expect, it } from 'vitest';
import type { Factory, Unit, UnitRun } from '#lib/api/types';
import { stepsOf } from '#lib/work/steps';

const line = (automation_id: string, next: string[] = []) => ({
	automation_id,
	name: automation_id.toUpperCase(),
	next
});
const factories = [
	{ id: 'f1', lines: [line('doc'), line('review', ['doc']), line('code', ['review']), line('other')] }
] as unknown as Factory[];
const unit = (over: Partial<Unit> = {}) =>
	({ place: 'factory', factory_id: 'f1', line_id: 'review', state: 'in_progress', ...over }) as Unit;
const run = (line_id: string, status: UnitRun['status'], over: Partial<UnitRun> = {}) =>
	({ id: `${line_id}-${status}`, line_id, line_name: line_id.toUpperCase(), status, paused: false, ...over }) as UnitRun;
const states = (of: Unit, runs: UnitRun[]) => stepsOf(of, runs, factories).map((s) => s.state);

describe('stepsOf', () => {
	it('lists the lines of the chain in the order they run, without the others', () => {
		const steps = stepsOf(unit(), [run('code', 'succeeded')], factories);
		expect(steps.map((s) => s.name)).toEqual(['CODE', 'REVIEW', 'DOC']);
	});

	it.each([
		['running', unit(), run('review', 'running'), 'running'],
		['paused', unit(), run('review', 'running', { paused: true }), 'paused'],
		['starting', unit(), null, 'starting'],
		['waiting', unit({ state: 'waiting' }), run('review', 'succeeded'), 'waiting'],
		['failed', unit({ state: 'stalled' }), run('review', 'failed'), 'failed'],
		['stopped', unit({ state: 'rejected' }), run('review', 'stopped'), 'stopped']
	])('says where a unit %s stands', (_, of, latest, state) => {
		const runs = [run('code', 'succeeded'), ...(latest ? [latest] : [])];
		expect(states(of, runs)).toEqual(['done', state, 'todo']);
	});

	it('has the lines after the current one to come, even if they ran before', () => {
		const runs = [run('code', 'succeeded'), run('review', 'succeeded'), run('code', 'running')];
		expect(states(unit({ line_id: 'code' }), runs)).toEqual(['running', 'todo', 'todo']);
	});

	it('counts the runs of each line and keeps its latest', () => {
		const runs = [run('code', 'failed'), run('code', 'succeeded'), run('review', 'running')];
		const [code, review] = stepsOf(unit(), runs, factories);
		expect([code.runs, code.runId, review.current]).toEqual([2, 'code-succeeded', true]);
	});

	it('has no current line on a workbench', () => {
		const steps = stepsOf(unit({ place: 'workbench' }), [run('code', 'succeeded')], factories);
		expect(steps.some((s) => s.current)).toBe(false);
		expect(steps.map((s) => s.state)).toEqual(['done', 'todo', 'todo']);
	});

	it('keeps the lines that ran when the factory is gone', () => {
		const runs = [run('code', 'succeeded'), run('review', 'failed')];
		expect(stepsOf(unit(), runs, []).map((s) => s.name)).toEqual(['CODE', 'REVIEW']);
	});
});

describe('stepsOf with a delivery', () => {
	const delivered = [
		{ ...factories[0], exits: [{ id: 'x1', name: 'Open a PR' }] }
	] as unknown as Factory[];
	const at = (over: Partial<Unit>) => unit({ line_id: 'doc', node_id: 'x1', ...over });
	const ran = run('doc', 'succeeded');
	const delivery = run('doc', 'succeeded', { id: 'd', exit_id: 'x1', line_name: 'Open a PR' });

	it('is a step of its own, under the name of the exit, and the current one', () => {
		const steps = stepsOf(at({ state: 'done' }), [ran, delivery], delivered);
		expect(steps.map((s) => [s.name, s.current, s.runs])).toEqual([
			['DOC', false, 1],
			['Open a PR', true, 1]
		]);
	});

	it('is shown starting before its run exists', () => {
		const steps = stepsOf(at({ state: 'in_progress' }), [ran], delivered);
		expect(steps.map((s) => [s.name, s.state])).toEqual([
			['DOC', 'done'],
			['Open a PR', 'starting']
		]);
	});
});
