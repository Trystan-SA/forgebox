import { listUnits } from '#lib/api/client';
import type { Unit } from '#lib/api/types';
import { failureMessage } from '#lib/work/errors';
import { latest } from '#lib/work/latest';
import { poll } from '#lib/work/live';

const EVERY = 5000;
const begin = latest();

export const workStore = $state({ units: [] as Unit[], loaded: false, failure: '' });

let watched = '';

export async function loadWork(): Promise<void> {
	const current = begin();
	try {
		const units = await listUnits(watched);
		if (!current()) return;
		workStore.units = units;
		workStore.loaded = true;
		workStore.failure = '';
	} catch (err) {
		if (current()) workStore.failure = failureMessage('Work not loaded', err);
		throw err;
	}
}

export function watchWork(projectId: string): () => void {
	if (projectId !== watched) {
		workStore.units = [];
		workStore.loaded = false;
		workStore.failure = '';
		watched = projectId;
	}
	loadWork().catch(() => {});
	return poll({ every: EVERY, load: loadWork, onFailure: () => {} });
}

export function keepWork(unit: Unit): void {
	begin();
	workStore.units = workStore.units.map((u) => (u.id === unit.id ? unit : u));
}
