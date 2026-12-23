import type { Factory, FactoryLine, HarnessKind, LineKind, LineSkill, Router, Unit, UnitRun, UnitState } from '#lib/api/types';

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

export function attention(units: Unit[]): Unit[] {
	return units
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

export function allWorkLabel(needing: number): string {
	if (needing === 0) return 'All work';
	return `All work, ${needing} ${needing === 1 ? 'needs' : 'need'} attention`;
}

function upTo(lines: FactoryLine[], lineId: string): Set<string> {
	const found = new Set([lineId]);
	for (const id of found) {
		for (const line of lines) {
			if (line.next?.includes(id)) found.add(line.automation_id);
		}
	}
	return found;
}

export function canContinue(unit: Unit, latest: UnitRun | null, factories: Factory[]): boolean {
	if (unit.place !== 'factory' || unit.state !== 'waiting') return false;
	if (latest?.status !== 'succeeded' || latest.line_id !== unit.line_id || latest.exit_id) return false;
	const factory = factories.find((f) => f.id === unit.factory_id);
	const lines = factory?.lines ?? [];
	const next = lines.find((line) => line.automation_id === unit.line_id)?.next ?? [];
	if (next.length > 0) {
		return lines.some(
			(line) =>
				next.includes(line.automation_id) && line.kind === 'agent' && line.harness === 'claude_code'
		);
	}
	const chain = upTo(lines, unit.line_id);
	const exit = factory?.exits?.find(
		(e) => e.kind === 'pull_request' && e.line_ids.some((id) => chain.has(id))
	);
	return exit?.harness === 'claude_code';
}

export interface WorkGroup {
	key: FactoryState | 'workbench';
	label: string;
	units: Unit[];
}

const GROUPS: WorkGroup['key'][] = ['in_progress', 'stalled', 'rejected', 'waiting', 'done', 'workbench'];

export function workGroups(units: Unit[], text: string): WorkGroup[] {
	const wanted = text.trim().toLowerCase();
	const found = units.filter((u) => `${u.title}\n${u.request}`.toLowerCase().includes(wanted));
	return GROUPS.map((key) => {
		const own = found.filter((u) => (u.place === 'workbench' ? 'workbench' : u.state) === key);
		return {
			key,
			label: key === 'workbench' ? 'Workbench' : STATE_LABELS[key],
			units:
				key !== 'workbench' && NEEDS_PERSON.includes(key)
					? attention(own)
					: own.sort((a, b) => b.created_at.localeCompare(a.created_at))
		};
	}).filter((group) => group.units.length > 0);
}
