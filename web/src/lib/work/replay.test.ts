import { describe, expect, it } from 'vitest';
import type { Factory, FactoryEntry, Unit, UnitRecord } from '#lib/api/types';
import { MAX_PAST, pastRequests, receivedText, replayOf, testEntries } from './replay';

const entry = (over: Partial<FactoryEntry> = {}): FactoryEntry => ({
	id: 'e1',
	kind: 'manual',
	name: 'Team',
	line_id: '',
	detached: false,
	form: null,
	at: null,
	...over
});

const unit = (id: string, over: Partial<Unit> = {}): Unit =>
	({ id, place: 'factory', factory_id: 'f1', request: `request ${id}`, created_at: `2026-12-0${id}T10:00:00Z`, ...over }) as Unit;

describe('testEntries', () => {
	it('keeps the manual entries that feed a line', () => {
		const factory = {
			entries: [entry(), entry({ id: 'e2', kind: 'sentry' }), entry({ id: 'e3', detached: true })]
		} as Factory;
		expect(testEntries(factory).map((e) => e.id)).toEqual(['e1']);
	});

	it('is empty for a factory without entries', () => {
		expect(testEntries({ entries: null } as unknown as Factory)).toEqual([]);
	});
});

describe('pastRequests', () => {
	it('lists the requests of the factory, newest first', () => {
		const list = pastRequests(
			[unit('1'), unit('3'), unit('2'), unit('4', { factory_id: 'other' }), unit('5', { place: 'workbench' }), unit('6', { request: ' ' })],
			'f1'
		);
		expect(list.map((u) => u.id)).toEqual(['3', '2', '1']);
	});

	it('keeps the latest ones only', () => {
		const many = Array.from({ length: MAX_PAST + 5 }, (_, i) =>
			unit(String(i), { created_at: `2026-12-07T10:${String(i).padStart(2, '0')}:00Z` })
		);
		expect(pastRequests(many, 'f1')).toHaveLength(MAX_PAST);
	});
});

describe('receivedText', () => {
	it('reads the first received record', () => {
		const records = [{ kind: 'opened', text: 'a' }, { kind: 'received', text: 'b' }, { kind: 'received', text: 'c' }] as UnitRecord[];
		expect(receivedText(records)).toBe('b');
		expect(receivedText([])).toBeNull();
	});
});

describe('replayOf', () => {
	const form = {
		fields: [
			{ key: 'title', label: 'Title', kind: 'text' as const, required: true, options: [] },
			{ key: 'count', label: 'Count', kind: 'number' as const, required: false, options: [] },
			{ key: 'shot', label: 'Screenshot', kind: 'image' as const, required: false, options: [] }
		]
	};

	it('sends again the text of an entry without a form', () => {
		expect(replayOf(entry(), unit('1'), null)).toEqual({ body: { text: 'request 1' }, skipped: [] });
	});

	it('sends again the fields of a form, without the images, and says which', () => {
		const journal = JSON.stringify({ title: 'Cart', count: 3, shot: { name: 'a.png', attachment: 'x' }, gone: 'ignored' });
		expect(replayOf(entry({ form }), unit('1'), journal)).toEqual({
			body: { fields: { title: 'Cart', count: '3' } },
			skipped: ['Screenshot']
		});
	});

	it.each([
		['no journal', null],
		['a journal that is not JSON', 'Title: Cart'],
		['a JSON list', '[1]'],
		['a JSON text', '"x"']
	])('cannot replay a form from %s', (_, journal) => {
		expect(replayOf(entry({ form }), unit('1'), journal)).toBeNull();
	});
});
