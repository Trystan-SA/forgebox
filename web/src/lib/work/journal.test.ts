import { describe, expect, it } from 'vitest';
import type { Factory, RecordKind, UnitRecord } from '#lib/api/types';
import { detail, elapsed, formatAt, isFolded, isLarge, isRaw, kindLabel, ofLatestRun, preview, rows, spent, thinkingSince, waiting } from './journal';

const factories = [
	{
		id: 'f1',
		lines: [
			{ automation_id: 'a1', name: 'Triage' },
			{ automation_id: 'a2', name: 'Code' }
		]
	}
] as unknown as Factory[];

function record(patch: Partial<UnitRecord>): UnitRecord {
	return {
		id: 'r1',
		unit_id: 'u1',
		at: '2026-12-07T16:24:05Z',
		kind: 'state',
		actor: 'ana',
		factory_id: 'f1',
		line_id: 'a2',
		node_id: '',
		from_line_id: '',
		from_state: '',
		to_state: '',
		text: '',
		usage: null,
		...patch
	};
}

describe('journal', () => {
	it.each([
		['moved', 'Moved'],
		['thought', 'Thinking'],
		['failed', 'Failed'],
		['received', 'Received'],
		['taken', 'Taken out']
	] as [RecordKind, string][])('names a %s record %s', (kind, label) => {
		expect(kindLabel(kind)).toBe(label);
	});

	it.each([
		['thought', true],
		['output', true],
		['failed', true],
		['state', false],
		['received', false]
	] as [RecordKind, boolean][])('shows %s text raw: %s', (kind, raw) => {
		expect(isRaw(kind)).toBe(raw);
	});

	it.each([
		[{ kind: 'moved', from_line_id: 'a1' }, 'Triage → Code'],
		[{ kind: 'moved' }, 'Code'],
		[{ kind: 'state', from_state: 'in_progress', to_state: 'rejected' }, 'In progress → Rejected'],
		[{ kind: 'failed', from_state: 'in_progress', to_state: 'stalled' }, 'In progress → Stalled'],
		[{ kind: 'taken', from_state: 'stalled', to_state: '' }, 'Stalled'],
		[{ kind: 'received' }, 'Code'],
		[{ kind: 'thought', line_id: 'gone' }, '']
	] as [Partial<UnitRecord>, string][])('describes %o as "%s"', (patch, expected) => {
		expect(detail(record(patch), factories)).toBe(expected);
	});

	it('writes the date and time to the second in the given zone', () => {
		expect(formatAt('2026-12-07T16:24:05Z', 'UTC')).toBe('2026-12-07 16:24:05');
		expect(formatAt('2026-12-07T23:59:59Z', 'Europe/Paris')).toBe('2026-12-08 00:59:59');
		expect(formatAt('nope')).toBe('nope');
	});

	it.each([
		['2026-12-07T16:00:00.000Z', '2026-12-07T16:00:00.250Z', '+250 ms'],
		['2026-12-07T16:00:00Z', '2026-12-07T16:00:07Z', '+7 s'],
		['2026-12-07T16:00:00Z', '2026-12-07T16:03:02Z', '+3 min 2 s'],
		['2026-12-07T16:00:00Z', '2026-12-07T18:05:00Z', '+2 h 5 min'],
		['2026-12-07T16:00:05Z', '2026-12-07T16:00:00Z', '+0 ms']
	])('measures the time from %s to %s as %s', (from, to, label) => {
		expect(elapsed(from, to)).toBe(label);
	});
});

describe('what an agent does', () => {
	it('does not repeat the line that is also the actor', () => {
		expect(detail(record({ kind: 'action', actor: 'Code' }), factories)).toBe('');
		expect(detail(record({ kind: 'received', actor: 'Manual (manual)' }), factories)).toBe('Code');
	});

	it.each([
		['action', 'Action', true],
		['result', 'Result', true]
	] as const)('names %s and keeps it as written', (kind, label, raw) => {
		expect(kindLabel(kind)).toBe(label);
		expect(isRaw(kind)).toBe(raw);
	});
});

describe('rows of the journal', () => {
	const list = (...items: [RecordKind, string, string?][]) =>
		rows(
			items.map(([kind, text, at], i) =>
				record({ id: `r${i}`, kind, text, actor: 'Code', ...(at ? { at } : {}) })
			),
			factories,
			'UTC'
		);

	it('joins a result to the action it directly follows', () => {
		const [row, ...others] = list(['action', 'Bash: ls -la\nwc'], ['result', 'a\nb']);
		expect(others).toEqual([]);
		expect(row.action).toEqual({
			tool: 'Bash',
			target: 'ls -la\nwc',
			result: 'a\nb',
			ended: '2026-12-07T16:24:05Z',
			outcome: '2 lines',
			failed: false
		});
	});

	it.each([
		['Error: no such file', 'Failed', true],
		['ok', '1 line', false]
	])('reads the result %j as %s', (text, outcome, failed) => {
		expect(list(['action', 'Read: a'], ['result', text])[0].action).toMatchObject({ outcome, failed });
	});

	it('gives an unanswered action no outcome', () => {
		expect(list(['action', 'Read: a'])[0].action).toMatchObject({ result: null, outcome: '' });
	});

	it('does not guess which of two waiting actions a result answers', () => {
		const out = list(['action', 'Read: a'], ['action', 'Read: b'], ['result', '1'], ['result', '2']);
		expect(out.map((r) => r.record.kind)).toEqual(['action', 'action', 'result', 'result']);
		expect(out.map((r) => r.action?.result ?? null)).toEqual([null, null, null, null]);
	});

	it('joins again once the agent has spoken', () => {
		const out = list(['action', 'Task: x'], ['thought', 't'], ['action', 'Read: a'], ['result', '1']);
		expect(out).toHaveLength(3);
		expect(out[2].action?.result).toBe('1');
	});

	it('writes a date once a day', () => {
		const out = list(
			['output', 'a', '2026-12-07T16:00:00Z'],
			['output', 'b', '2026-12-07T17:00:00Z'],
			['output', 'c', '2026-12-08T09:00:00Z']
		);
		expect(out.map((r) => r.day)).toEqual(['2026-12-07', '', '2026-12-08']);
		expect(out.map((r) => r.time)).toEqual(['16:00:00', '17:00:00', '09:00:00']);
	});

	it('writes the line and actor of an agent only when they change', () => {
		const out = list(['thought', 'a'], ['output', 'b'], ['state', '']);
		expect(out.map((r) => r.who)).toEqual(['Code', '', 'Code']);
	});

	it.each([
		['short', false],
		['1\n2\n3\n4\n5\n6', false],
		['1\n2\n3\n4\n5\n6\n7', true],
		['x'.repeat(401), true]
	])('knows a large text: %j', (text, large) => {
		expect(isLarge(text)).toBe(large);
	});

	it('previews the first line with words', () => {
		expect(preview('\n  \ndiff --git a b\nx')).toBe('diff --git a b');
	});
});

describe('the time of a step', () => {
	const at = (s: number) => `2026-12-23T10:00:${String(s).padStart(2, '0')}Z`;
	const of = (...list: [RecordKind, number, string][]) =>
		rows(list.map(([kind, s, text], i) => record({ id: `r${i}`, kind, at: at(s), text })), []);

	it.each([
		[0, 5, '5 s'],
		[0, 0, ''],
		[5, 0, '']
	])('from %i to %i reads %s', (from, to, expected) => {
		expect(spent(at(from), at(to))).toBe(expected);
	});

	it('ends with the result of the action', () => {
		const items = of(['action', 0, 'Bash: ls'], ['result', 7, 'a']);
		expect(items[0].action?.ended).toBe(at(7));
		expect(waiting(items, 0)).toBe(false);
		expect(thinkingSince(items)).toBe(at(7));
	});

	it('counts while the actions at the end have no result', () => {
		const items = of(['action', 0, 'Bash: a'], ['action', 1, 'Bash: b']);
		expect([waiting(items, 0), waiting(items, 1)]).toEqual([true, true]);
		expect(thinkingSince(items)).toBeNull();
	});

	it('stops once the agent went on without joining the result', () => {
		const items = of(['action', 0, 'Bash: a'], ['output', 3, 'done']);
		expect(waiting(items, 0)).toBe(false);
		expect(thinkingSince(items)).toBe(at(3));
	});

	it.each([
		['no run to split on', null, 0],
		['the records before the latest run', at(5), 1],
		['all of them when the latest run wrote nothing', at(30), 2]
	])('folds %s', (_, since, folded) => {
		const records = [record({ at: at(1) }), record({ at: at(6) })];
		expect(ofLatestRun(records, since).previous).toHaveLength(folded);
	});
});

describe('a prompt and a setup', () => {
	it.each([
		['prompt', 'Prompt'],
		['setup', 'Setup']
	] as const)('names a %s, keeps it as written and folds it', (kind, label) => {
		expect(kindLabel(kind)).toBe(label);
		expect(isRaw(kind)).toBe(true);
		expect(isFolded(kind, 'short')).toBe(true);
	});

	it.each([
		['result', 'short', true],
		['output', 'short', false],
		['output', 'x'.repeat(401), true]
	] as const)('folds a %s', (kind, text, folded) => {
		expect(isFolded(kind, text)).toBe(folded);
	});
});

describe('what a step cost', () => {
	const at = (s: number) => `2026-12-23T10:00:${String(s).padStart(2, '0')}Z`;
	const of = (...list: [RecordKind, number, Partial<UnitRecord>?][]) =>
		rows(list.map(([kind, s, patch], i) => record({ id: `r${i}`, kind, at: at(s), text: 'x', ...patch })), []);

	it.each([
		['thought', '7 s'],
		['output', '7 s'],
		['setup', '7 s'],
		['state', ''],
		['prompt', '']
	] as const)('times a %s from the record before: %j', (kind, took) => {
		expect(of(['moved', 0], [kind, 7])[1].took).toBe(took);
	});

	it('times from a result that was joined to its action', () => {
		const items = of(['action', 0], ['result', 4], ['thought', 9]);
		expect(items[1].took).toBe('5 s');
	});

	it('has no time for the first record', () => {
		expect(of(['thought', 3])[0].took).toBe('');
	});

	it('writes the tokens of a response and where they went', () => {
		const usage = { input_tokens: 2, cache_read_tokens: 23_735, cache_write_tokens: 146, output_tokens: 109 };
		expect(of(['thought', 0, { usage }])[0].tokens).toEqual({
			label: '24k tokens',
			detail: '2 input, 109 output, 23735 cache read, 146 cache write'
		});
	});

	it('writes none when the record has no usage', () => {
		expect(of(['thought', 0, { usage: null }])[0].tokens).toBeNull();
	});
});
