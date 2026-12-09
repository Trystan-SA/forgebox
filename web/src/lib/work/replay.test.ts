import { describe, expect, it } from 'vitest';
import type { Factory, FactoryEntry, FormField, FormFieldKind, Unit, UnitRecord } from '#lib/api/types';
import {
	DEFAULT_SEARCH,
	PAGE_SIZE,
	appendPage,
	isFiltered,
	RANGES,
	receivedText,
	replayOf,
	requestQuery,
	sinceOf,
	summaryOf,
	testEntries
} from './replay';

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

describe('sinceOf', () => {
	const now = new Date('2026-12-09T12:00:00.000Z');

	it.each([
		['any', null],
		['day', '2026-12-08T12:00:00.000Z'],
		['week', '2026-12-02T12:00:00.000Z'],
		['month', '2026-11-09T12:00:00.000Z'],
		['year', '2025-12-09T12:00:00.000Z']
	] as const)('goes back from now for %s', (range, since) => {
		expect(sinceOf(range, now)).toBe(since);
	});

	it('offers the ranges of the spec, any time first', () => {
		expect(RANGES.map((r) => r.label)).toEqual(['Any time', 'Last 24 hours', 'Last 7 days', 'Last 30 days', 'Last year']);
	});
});

describe('requestQuery', () => {
	const now = new Date('2026-12-09T12:00:00.000Z');
	const base = { text: '', scope: 'this' as const, state: '' as const, range: 'any' as const };

	it('asks for the newest requests of the factory, one page at a time', () => {
		expect(requestQuery(base, 'p1', 'f1', 0, now)).toEqual({
			project_id: 'p1',
			place: 'factory',
			factory_id: 'f1',
			newest_first: 'true',
			limit: String(PAGE_SIZE),
			offset: '0'
		});
	});

	it('leaves the factory out for all factories and adds the criteria that are set', () => {
		expect(requestQuery({ text: '  dark ', scope: 'all', state: 'done', range: 'week' }, 'p1', 'f1', 40, now)).toEqual({
			project_id: 'p1',
			place: 'factory',
			q: 'dark',
			state: 'done',
			since: '2026-12-02T12:00:00.000Z',
			newest_first: 'true',
			limit: String(PAGE_SIZE),
			offset: '40'
		});
	});
});

describe('summaryOf', () => {
	it.each([
		['the first line under the title', 'Fix cart\nIt crashes', 'Fix cart', 'It crashes'],
		['nothing when the request is the title', 'Fix cart', 'Fix cart', ''],
		['the first field of a form', 'Title: Fix cart\nPriority: High', 'Fix cart', 'Title: Fix cart'],
		['nothing for an empty request', '', 'Fix cart', ''],
		['blank lines skipped', 'Fix cart\n\n  \nSecond', 'Fix cart', 'Second']
	])('gives %s', (_, request, title, expected) => {
		expect(summaryOf({ request, title } as Unit)).toBe(expected);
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
	const field = (key: string, kind: FormFieldKind, over: Partial<FormField> = {}): FormField => ({
		key,
		label: key[0].toUpperCase() + key.slice(1),
		kind,
		required: false,
		options: [],
		...over
	});
	const form = {
		fields: [
			field('title', 'text', { required: true }),
			field('count', 'number'),
			field('level', 'choice', { options: ['Low', 'High'] }),
			field('shot', 'image')
		]
	};

	it('takes the text of a request for an input without a form', () => {
		expect(replayOf(entry(), unit('1'), null)).toEqual({ values: {}, text: 'request 1', ignored: [], left: [] });
	});

	it('takes the text of a request for an input whose form has no field', () => {
		expect(replayOf(entry({ form: { fields: [] } }), unit('1'), null)).toEqual({
			values: {},
			text: 'request 1',
			ignored: [],
			left: []
		});
	});

	it('fills the fields of a form by key, and names the keys it no longer has', () => {
		const journal = JSON.stringify({ title: 'Cart', count: 3, level: 'High', gone: 'x' });
		expect(replayOf(entry({ form }), unit('1'), journal)).toEqual({
			values: { title: 'Cart', count: '3', level: 'High', shot: null },
			text: null,
			ignored: ['gone'],
			left: []
		});
	});

	it('leaves an image out, and names it', () => {
		const journal = JSON.stringify({ title: 'Cart', shot: { name: 'a.png', attachment: 'x' } });
		expect(replayOf(entry({ form }), unit('1'), journal)).toEqual({
			values: { title: 'Cart', count: null, level: null, shot: null },
			text: null,
			ignored: [],
			left: ['Shot']
		});
	});

	it('leaves out a choice that no longer exists', () => {
		const journal = JSON.stringify({ level: 'Urgent', count: 2 });
		expect(replayOf(entry({ form }), unit('1'), journal)).toEqual({
			values: { title: null, count: '2', level: null, shot: null },
			text: null,
			ignored: [],
			left: ['Level']
		});
	});

	it('puts the text of a request received by a free text input in the first text field', () => {
		expect(replayOf(entry({ form }), unit('1', { request: 'Dark mode' }), 'Dark mode')).toEqual({
			values: { title: 'Dark mode', count: null, level: null, shot: null },
			text: null,
			ignored: [],
			left: []
		});
	});

	it.each([
		['no journal', null],
		['a free text with no text field to take it', 'Dark mode'],
		['a JSON list with no text field to take it', '[1]']
	])('cannot fill a form from %s', (_, journal) => {
		const only = { fields: [field('count', 'number')] };
		expect(replayOf(entry({ form: only }), unit('1'), journal)).toBeNull();
	});
});

describe('isFiltered', () => {
	it.each([
		['the default search', {}, false],
		['a text of blanks', { text: '   ' }, false],
		['a text', { text: 'dark' }, true],
		['all factories', { scope: 'all' }, true],
		['a state', { state: 'done' }, true],
		['a range', { range: 'week' }, true]
	] as const)('is %s', (_, over, expected) => {
		expect(isFiltered({ ...DEFAULT_SEARCH, ...over })).toBe(expected);
	});
});

describe('appendPage', () => {
	it('adds the units of the next page after the ones shown', () => {
		expect(appendPage([unit('1'), unit('2')], [unit('3')]).map((u) => u.id)).toEqual(['1', '2', '3']);
	});

	it('drops a unit that a shifted page repeats', () => {
		expect(appendPage([unit('1'), unit('2')], [unit('2'), unit('3')]).map((u) => u.id)).toEqual(['1', '2', '3']);
	});

	it('keeps the list when the page is empty', () => {
		expect(appendPage([unit('1')], []).map((u) => u.id)).toEqual(['1']);
	});
});
