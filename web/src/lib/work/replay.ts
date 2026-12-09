import type { Factory, FactoryEntry, FormUpload, Unit, UnitRecord, UnitState } from '#lib/api/types';
import { emptyValues, type Values } from '#lib/work/form';

export const PAGE_SIZE = 20;

export type Body = { text: string } | { fields: Record<string, string | FormUpload> };

export function testEntries(factory: Factory): FactoryEntry[] {
	return (factory.entries ?? []).filter((e) => e.kind === 'manual' && !e.detached);
}

export function receivedText(records: UnitRecord[]): string | null {
	return records.find((r) => r.kind === 'received')?.text ?? null;
}

export type Range = 'any' | 'day' | 'week' | 'month' | 'year';

export const RANGES: { id: Range; label: string }[] = [
	{ id: 'any', label: 'Any time' },
	{ id: 'day', label: 'Last 24 hours' },
	{ id: 'week', label: 'Last 7 days' },
	{ id: 'month', label: 'Last 30 days' },
	{ id: 'year', label: 'Last year' }
];

const RANGE_DAYS: Record<Exclude<Range, 'any'>, number> = { day: 1, week: 7, month: 30, year: 365 };

export function sinceOf(range: Range, now: Date): string | null {
	if (range === 'any') return null;
	return new Date(now.getTime() - RANGE_DAYS[range] * 86_400_000).toISOString();
}

export interface PastSearch {
	text: string;
	scope: 'this' | 'all';
	state: Exclude<UnitState, ''> | '';
	range: Range;
}

export function requestQuery(
	search: PastSearch,
	projectId: string,
	factoryId: string,
	offset: number,
	now: Date
): Record<string, string> {
	const query: Record<string, string> = { project_id: projectId, place: 'factory' };
	if (search.scope === 'this') query.factory_id = factoryId;
	const text = search.text.trim();
	if (text !== '') query.q = text;
	if (search.state !== '') query.state = search.state;
	const since = sinceOf(search.range, now);
	if (since) query.since = since;
	return { ...query, newest_first: 'true', limit: String(PAGE_SIZE), offset: String(offset) };
}

export function summaryOf(unit: Pick<Unit, 'request' | 'title'>): string {
	return (
		unit.request
			.split('\n')
			.map((line) => line.trim())
			.find((line) => line !== '' && line !== unit.title) ?? ''
	);
}

export interface Replay {
	values: Values;
	text: string | null;
	ignored: string[];
	left: string[];
}

function recorded(text: string | null): Record<string, unknown> | null {
	if (text === null) return null;
	try {
		const payload: unknown = JSON.parse(text);
		return typeof payload === 'object' && payload !== null && !Array.isArray(payload)
			? (payload as Record<string, unknown>)
			: null;
	} catch {
		return null;
	}
}

function isImage(value: unknown): boolean {
	return typeof value === 'object' && value !== null && 'attachment' in value;
}

export function replayOf(entry: FactoryEntry, unit: Unit, journalText: string | null): Replay | null {
	const form = entry.form;
	if (!form || form.fields.length === 0) return { values: {}, text: unit.request, ignored: [], left: [] };
	if (journalText === null) return null;
	const values = emptyValues(form);
	const left: string[] = [];
	const ignored: string[] = [];
	const payload = recorded(journalText);
	if (payload) {
		for (const key of Object.keys(payload)) {
			if (!form.fields.some((f) => f.key === key)) ignored.push(key);
		}
		for (const field of form.fields) {
			const value = payload[field.key];
			if (value === undefined || value === null) continue;
			if (isImage(value)) {
				left.push(field.label);
			} else if (typeof value === 'string' || typeof value === 'number') {
				const text = String(value);
				const unknownChoice = field.kind === 'choice' && !field.options.includes(text);
				if (unknownChoice || field.kind === 'image') left.push(field.label);
				else values[field.key] = text;
			}
		}
	} else {
		const first = form.fields.find((f) => f.kind === 'text' || f.kind === 'long_text');
		if (!first) return null;
		values[first.key] = journalText;
	}
	return { values, text: null, ignored, left };
}

export const DEFAULT_SEARCH: PastSearch = { text: '', scope: 'this', state: '', range: 'any' };

export function isFiltered(search: PastSearch): boolean {
	return (
		search.text.trim() !== '' ||
		search.state !== DEFAULT_SEARCH.state ||
		search.range !== DEFAULT_SEARCH.range ||
		search.scope !== DEFAULT_SEARCH.scope
	);
}

export function appendPage(shown: Unit[], page: Unit[]): Unit[] {
	const known = new Set(shown.map((u) => u.id));
	return [...shown, ...page.filter((u) => !known.has(u.id))];
}
