import { describe, expect, it } from 'vitest';
import type { UnitRun } from '#lib/api/types';
import {
	atBottom,
	contextLabel,
	contextNearlyFull,
	apiPrice,
	costNote,
	limitUsage,
	tokenDetail,
	costLabel,
	headline,
	runsPerStep,
	runError,
	durationLabel,
	journalMoved,
	runStatusLabel,
	runTokens,
	shouldPoll,
	tokensLabel
} from './run';

function run(patch: Partial<UnitRun> = {}): UnitRun {
	return {
		id: 'r1',
		unit_id: 'u1',
		factory_id: 'f1',
		line_id: 'a',
		line_name: 'Coder',
		exit_id: '',
		model: '',
		status: 'running',
		paused: false,
		activity: '',
		turns: 0,
		tool_calls: 0,
		input_tokens: 0,
		cache_read_tokens: 0,
		cache_write_tokens: 0,
		output_tokens: 0,
		context_tokens: 0,
		context_window: 0,
		cost_usd: null,
		quota: null,
		error: '',
		started_at: '2026-12-22T10:00:00Z',
		ended_at: null,
		...patch
	};
}

describe('run', () => {
	it.each([
		['running', 'Running'],
		['succeeded', 'Succeeded'],
		['failed', 'Failed'],
		['stopped', 'Stopped']
	] as const)('names the status %s', (status, label) => {
		expect(runStatusLabel(status)).toBe(label);
	});

	it.each([
		[0, '0'],
		[999, '999'],
		[1000, '1k'],
		[19_920, '19.9k'],
		[1_000_000, '1M'],
		[1_250_000, '1.3M']
	])('writes %d tokens as %s', (count, label) => {
		expect(tokensLabel(count)).toBe(label);
	});

	it('adds every kind of token', () => {
		expect(
			runTokens(run({ input_tokens: 1, cache_read_tokens: 2, cache_write_tokens: 3, output_tokens: 4 }))
		).toBe(10);
	});

	it.each([
		[{ cost_usd: 0.037 }, '$0.04'],
		[{ cost_usd: 12 }, '$12.00'],
		[{ cost_usd: 0.001 }, '< $0.01'],
		[{ cost_usd: 0 }, '$0.00'],
		[{ cost_usd: null }, null],
		[{ cost_usd: null, status: 'stopped' as const }, 'Unknown']
	])('never shows an unknown cost as zero: %o', (patch, label) => {
		expect(costLabel(run(patch))).toBe(label);
	});

	it.each([
		[{ context_tokens: 0 }, '—'],
		[{ context_tokens: 19_920 }, '19.9k'],
		[{ context_tokens: 50_000, context_window: 200_000 }, '50.00/200k (25%)'],
		[{ context_tokens: 99_400, context_window: 1_000_000 }, '0.10/1M (10%)'],
		[{ context_tokens: 500, context_window: 200_000 }, '0.50/200k (0%)']
	])('shows the context %o', (patch, label) => {
		expect(contextLabel(run(patch))).toBe(label);
	});

	it.each([
		['2026-12-22T10:00:42Z', '42 s'],
		['2026-12-22T10:03:05Z', '3 min 5 s'],
		['2026-12-22T11:02:00Z', '1 h 2 min']
	])('lasts until it ended at %s', (ended_at, label) => {
		expect(durationLabel(run({ ended_at }), 0)).toBe(label);
	});

	it('lasts until now while it runs', () => {
		expect(durationLabel(run(), Date.parse('2026-12-22T10:00:07Z'))).toBe('7 s');
	});

	it.each([
		['in_progress', [], true],
		['in_progress', [run({ status: 'failed' })], true],
		['waiting', [run()], true],
		['waiting', [run({ status: 'succeeded' })], false],
		['stalled', [], false]
	] as const)('refreshes a unit %s', (state, runs, expected) => {
		expect(shouldPoll(state, [...runs])).toBe(expected);
	});

	it.each([
		[{ scrollTop: 100, clientHeight: 100, scrollHeight: 200 }, true],
		[{ scrollTop: 80, clientHeight: 100, scrollHeight: 200 }, true],
		[{ scrollTop: 0, clientHeight: 100, scrollHeight: 200 }, false]
	])('follows the last record only from the bottom: %o', (box, expected) => {
		expect(atBottom(box)).toBe(expected);
	});
});

describe('journalMoved', () => {
	const run = { id: 'r1', status: 'running', activity: 'Bash: ls', turns: 1, tool_calls: 1 } as UnitRun;

	it.each([
		['nothing changed', run, false],
		['a new action', { ...run, tool_calls: 2 }, true],
		['another activity', { ...run, activity: 'Read a.txt' }, true],
		['the run ended', { ...run, status: 'succeeded' as const }, true],
		['only the time passed', { ...run }, false],
		['a response ended', { ...run, output_tokens: 9 }, true]
	])('when %s', (_, next, moved) => {
		expect(journalMoved([run], [next])).toBe(moved);
	});
});

describe('the status line of a unit', () => {
	it.each([
		['in_progress', 'running', 'Running', 'running'],
		['in_progress', 'succeeded', 'In progress', 'neutral'],
		['in_progress', null, 'In progress', 'neutral'],
		['stalled', 'failed', 'Stalled', 'warning'],
		['rejected', 'running', 'Rejected', 'error'],
		['done', 'succeeded', 'Done', 'success'],
		['waiting', null, 'Waiting for a person', 'warning']
	] as const)('reads %s with a %s run as %s', (state, status, label, tone) => {
		const unit = { state, line_id: 'a' };
		expect(headline(unit, status ? run({ status }) : null)).toMatchObject({ label, tone });
	});

	it.each([
		['a', 'opus', 'opus'],
		['b', 'opus', '']
	])('names the model only of a run on the line %s', (line_id, model, expected) => {
		expect(headline({ state: 'in_progress', line_id }, run({ model })).model).toBe(expected);
	});

	it.each([
		['boom', '', 'boom'],
		['boom', 'boom', ''],
		['', '', '']
	])('shows the run error %j beside the reason %j as %j', (error, reason, shown) => {
		expect(runError(run({ error }), reason)).toBe(shown);
	});
});

describe('runsPerStep', () => {
	it.each([
		[[], []],
		[['a'], [1]],
		[['a', 'b', 'a', 'a'], [3, 1]]
	])('counts the runs of %j on each line', (lines, expected) => {
		const steps = runsPerStep(lines.map((line_id) => run({ line_id })));
		expect(steps.map((step) => step.count)).toEqual(expected);
	});
});

describe('a paused run', () => {
	it('reads Paused', () => {
		expect(headline({ state: 'in_progress', line_id: 'a' }, run({ paused: true }))).toMatchObject({ label: 'Paused', tone: 'warning' });
	});
});

describe('the API list price of a run', () => {
	const quota = { five_hour: { used: 0.42, spent: 0.03, resets_at: 1 }, seven_day: null };

	it.each([
		['billed with an API key', { cost_usd: 0.66, status: 'succeeded' as const }, '$0.66', true],
		['not billed on a subscription', { cost_usd: 0.66, quota }, '$0.66', false],
		['under a cent', { cost_usd: 0.004, quota }, '< $0.01', false],
		['not there yet while it runs', {}, '—', true],
		['unknown once it ended', { status: 'stopped' as const }, 'Unknown', true]
	])('is %s', (_, patch, label, billed) => {
		expect(apiPrice(run(patch))).toEqual({ label, billed });
	});

	it.each([
		[{ cost_usd: 0.66, status: 'succeeded' as const }, /^Claude Code computes it .* list price/],
		[{ cost_usd: 0.66, quota }, /subscription is not billed/],
		[{}, /when the run ends/],
		[{ status: 'stopped' as const }, /did not report/]
	])('says where it comes from: %o', (patch, note) => {
		expect(costNote(run(patch))).toMatch(note);
	});
});

describe('the tokens of a run', () => {
	it('names each count', () => {
		const counts = { input_tokens: 12, cache_write_tokens: 3400, cache_read_tokens: 1_250_000, output_tokens: 0 };
		expect(tokenDetail(run(counts))).toBe('12 input · 3.4k cache write · 1.3M cache read · 0 output');
	});
});

describe('a run on a subscription', () => {
	const quota = {
		five_hour: { used: 0.42, spent: 0.03, resets_at: 1 },
		seven_day: { used: 0.12, spent: 0, resets_at: 2 }
	};

	it.each([
		[{ quota }, '3% of 5 h · < 1% of week'],
		[{ quota, status: 'stopped' as const }, '3% of 5 h · < 1% of week'],
		[{ quota: { five_hour: null, seven_day: quota.seven_day }, cost_usd: 1 }, '< 1% of week']
	])('costs a share of the limits, %o', (patch, label) => {
		expect(costLabel(run(patch))).toBe(label);
	});

	it.each([
		[
			quota,
			[
				{ label: 'Session (5 h)', spent: '3%', used: '42% used' },
				{ label: 'Week', spent: '< 1%', used: '12% used' }
			]
		],
		[{ five_hour: null, seven_day: quota.seven_day }, [{ label: 'Week', spent: '< 1%', used: '12% used' }]],
		[null, []]
	])('takes a share of each limit: %o', (limits, expected) => {
		expect(limitUsage(run({ quota: limits }))).toEqual(expected);
	});
});

describe('contextNearlyFull', () => {
	it.each([
		['an unknown share', null, false],
		['a small one', 21, false],
		['just under the limit', 79, false],
		['the limit', 80, true],
		['a full window', 100, true]
	])('reads %s', (_, share, full) => {
		expect(contextNearlyFull(share)).toBe(full);
	});
});
