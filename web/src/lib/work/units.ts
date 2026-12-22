import type { Factory, HarnessKind, LineKind, LineSkill, Router, Unit, UnitState } from '#lib/api/types';

export type FactoryState = Exclude<UnitState, ''>;

export const STATE_LABELS: Record<FactoryState, string> = {
	in_progress: 'In progress',
	waiting: 'Waiting for a person',
	stalled: 'Stalled',
	rejected: 'Rejected',
	done: 'Done'
};

const TAKEABLE: UnitState[] = ['waiting', 'stalled', 'rejected'];

export function stateLabel(state: UnitState): string {
	return state === '' ? '' : STATE_LABELS[state];
}

export function canTake(unit: Unit): boolean {
	return unit.place === 'factory' && TAKEABLE.includes(unit.state);
}

export function canRelaunch(unit: Unit): boolean {
	return unit.place === 'factory' && unit.state === 'stalled';
}

export function canReject(unit: Unit): boolean {
	return unit.place === 'factory' && unit.state === 'in_progress';
}

export interface Station {
	id: string;
	name: string;
	kind: LineKind;
	skills: LineSkill[];
	router: Router | null;
	next: string[];
	harness: HarnessKind | null;
	model: string;
	units: Unit[];
}

export function stations(factory: Factory, units: Unit[]): Station[] {
	const inFactory = units.filter((u) => u.place === 'factory' && u.factory_id === factory.id);
	const lines = (factory.lines ?? []).map((line) => ({
		id: line.automation_id,
		name: line.name,
		kind: line.kind,
		skills: line.skills ?? [],
		router: line.router,
		next: line.next ?? [],
		harness: line.harness,
		model: line.model,
		units: inFactory.filter((u) => u.line_id === line.automation_id)
	}));
	return lines;
}

const NEEDS_PERSON: UnitState[] = ['waiting', 'stalled'];

export function onFloor(all: Station[]): Station[] {
	return all.map((s) => ({ ...s, units: s.units.filter((u) => !NEEDS_PERSON.includes(u.state)) }));
}

export function attention(all: Station[]): Unit[] {
	return all
		.flatMap((s) => s.units)
		.filter((u) => NEEDS_PERSON.includes(u.state))
		.sort((a, b) => a.updated_at.localeCompare(b.updated_at));
}

export function isWorking(station: Station): boolean {
	return station.kind === 'agent' && station.units.some((u) => u.state === 'in_progress');
}

export function lineName(factories: Factory[], factoryId: string, lineId: string): string {
	const factory = factories.find((f) => f.id === factoryId);
	const line = (factory?.lines ?? []).find((l) => l.automation_id === lineId);
	return line?.name ?? '';
}

const WORKER_NAME = /^Worker (\d+)$/;

export function nextWorkerName(units: Unit[]): string {
	const numbers = units.map((u) => Number(WORKER_NAME.exec(u.title)?.[1] ?? 0));
	return `Worker ${Math.max(0, ...numbers) + 1}`;
}

export function unitAfterRemoval(
	units: Unit[],
	removedId: string,
	selectedId: string | null
): string | null {
	if (selectedId !== removedId) return selectedId;
	const index = units.findIndex((u) => u.id === removedId);
	const rest = units.filter((u) => u.id !== removedId);
	return rest[Math.min(index, rest.length - 1)]?.id ?? null;
}
