import type { Factory, FactoryEntry, FormUpload, Unit, UnitRecord } from '#lib/api/types';

export const MAX_PAST = 20;

export type Body = { text: string } | { fields: Record<string, string | FormUpload> };

export function testEntries(factory: Factory): FactoryEntry[] {
	return (factory.entries ?? []).filter((e) => e.kind === 'manual' && !e.detached);
}

export function pastRequests(units: Unit[], factoryId: string): Unit[] {
	return units
		.filter((u) => u.place === 'factory' && u.factory_id === factoryId && u.request.trim() !== '')
		.sort((a, b) => (a.created_at < b.created_at ? 1 : a.created_at > b.created_at ? -1 : 0))
		.slice(0, MAX_PAST);
}

export function receivedText(records: UnitRecord[]): string | null {
	return records.find((r) => r.kind === 'received')?.text ?? null;
}

export interface Replay {
	body: Body;
	skipped: string[];
}

function isImage(value: unknown): boolean {
	return typeof value === 'object' && value !== null && 'attachment' in value;
}

export function replayOf(entry: FactoryEntry, unit: Unit, journalText: string | null): Replay | null {
	if (!entry.form) return { body: { text: unit.request }, skipped: [] };
	if (journalText === null) return null;
	let payload: unknown;
	try {
		payload = JSON.parse(journalText);
	} catch {
		return null;
	}
	if (typeof payload !== 'object' || payload === null || Array.isArray(payload)) return null;
	const fields: Record<string, string> = {};
	const skipped: string[] = [];
	for (const field of entry.form.fields) {
		const value = (payload as Record<string, unknown>)[field.key];
		if (value === undefined || value === null) continue;
		if (isImage(value)) {
			skipped.push(field.label);
			continue;
		}
		if (typeof value === 'string' || typeof value === 'number') fields[field.key] = String(value);
	}
	return { body: { fields }, skipped };
}
