import { describe, expect, it } from 'vitest';
import type { RecordKind, UnitRecord, Usage } from '#lib/api/types';
import { spendOf } from '#lib/work/spend';

const usage = (input: number, write: number, read: number, output: number): Usage => ({
	input_tokens: input,
	cache_write_tokens: write,
	cache_read_tokens: read,
	output_tokens: output
});

let next = 0;
function record(kind: RecordKind, text: string, spent: Usage | null = null): UnitRecord {
	next += 1;
	return { id: `r${next}`, kind, text, usage: spent } as UnitRecord;
}

describe('spendOf', () => {
	it('gives the tokens of a response to the tool calls it made', () => {
		const spend = spendOf([
			record('thought', 'Look around', usage(1, 2, 3, 4)),
			record('action', 'Read: a.rs\nmore'),
			record('action', 'Bash: ls'),
			record('result', 'ok'),
			record('action', 'Edit: b.rs', usage(10, 20, 30, 40))
		]);
		expect(spend.calls.map((call) => [call.tools, call.usage])).toEqual([
			[['Read: a.rs', 'Bash: ls'], usage(1, 2, 3, 4)],
			[['Edit: b.rs'], usage(10, 20, 30, 40)]
		]);
		expect(spend.other).toBeNull();
		expect(spend.total).toEqual(usage(11, 22, 33, 44));
	});

	it('keeps apart the responses that called no tool', () => {
		const spend = spendOf([
			record('output', 'Done', usage(1, 1, 1, 1)),
			record('output', 'Really done', usage(2, 2, 2, 2))
		]);
		expect(spend.calls).toEqual([]);
		expect(spend.other).toEqual(usage(3, 3, 3, 3));
		expect(spend.total).toEqual(usage(3, 3, 3, 3));
	});

	it.each([
		['nothing was recorded', []],
		['no response reported its tokens', [record('action', 'Read: a.rs')]]
	])('has no total when %s', (_, records) => {
		expect(spendOf(records)).toEqual({ calls: [], other: null, total: null });
	});
});
