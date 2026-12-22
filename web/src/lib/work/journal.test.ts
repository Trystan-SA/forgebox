import { describe, expect, it } from 'vitest';
import type { Factory, RecordKind, UnitRecord } from '#lib/api/types';
import { detail, elapsed, formatAt, isRaw, kindLabel } from './journal';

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
