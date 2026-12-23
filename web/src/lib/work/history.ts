import type { Factory, Handoff, Unit, UnitRecord, UnitRun, UnitState } from '#lib/api/types';
import { factoryHref } from '#lib/work/nav';

export function whereLabel(unit: Unit, factories: Factory[]): string {
	if (unit.place === 'workbench') return 'Workbench';
	return factories.find((f) => f.id === unit.factory_id)?.name ?? 'Factory';
}

export function unitHref(unit: Unit): string {
	return `/work?unit=${unit.id}`;
}

export function sourceLink(unit: Unit): { label: string; href: string } {
	return unit.place === 'workbench'
		? { label: 'Open worker', href: `/workbench?unit=${unit.id}` }
		: { label: 'Open factory', href: factoryHref(unit.factory_id) };
}

export interface SendTarget {
	key: string;
	factoryId: string;
	lineId: string;
	label: string;
}

export function sendTargets(factories: Factory[]): SendTarget[] {
	return factories.flatMap((f) =>
		(f.lines ?? [])
			.filter((l) => l.kind === 'agent' && l.harness === 'claude_code')
			.map((l) => ({
				key: `${f.id}/${l.automation_id}`,
				factoryId: f.id,
				lineId: l.automation_id,
				label: `${f.name} · ${l.name}`
			}))
	);
}

export function defaultTarget(
	targets: SendTarget[],
	history: Pick<Handoff, 'factory_id' | 'line_id'>[]
): string {
	const last = history.at(-1);
	const previous = last && targets.find((t) => t.key === `${last.factory_id}/${last.line_id}`);
	return (previous ?? targets[0])?.key ?? '';
}

function arrives(record: UnitRecord): boolean {
	if (record.kind === 'state') return record.to_state === 'in_progress';
	return record.kind === 'received' || record.kind === 'sent' || record.kind === 'moved';
}

export function runRecords(records: UnitRecord[], runs: UnitRun[], runId: string): UnitRecord[] {
	const starts = runs.map((run) => {
		const started = Date.parse(run.started_at);
		const arrival = records.findLast((r) => arrives(r) && Date.parse(r.at) <= started);
		return arrival ? Date.parse(arrival.at) : started;
	});
	const index = runs.findIndex((run) => run.id === runId);
	if (index < 0) return records;
	const from = index === 0 ? -Infinity : starts[index];
	const to = starts[index + 1] ?? Infinity;
	return records.filter((r) => Date.parse(r.at) >= from && Date.parse(r.at) < to);
}

export function numberedRuns(runs: UnitRun[]): { run: UnitRun; n: number }[] {
	return runs.map((run, index) => ({ run, n: index + 1 })).reverse();
}

const OPENED = /^Pull request opened: (https:\/\/github\.com\/\S+)$/;

export function openedPull(reason: string): string | null {
	return OPENED.exec(reason)?.[1] ?? null;
}

export function replayLabel(run: Pick<UnitRun, 'line_name'>, place: Unit['place']): string {
	const label = `Replay node ${run.line_name}`;
	return place === 'workbench' ? `${label} (stops the worker)` : label;
}

export function replayable(unit: Pick<Unit, 'state'>, runs: number): boolean {
	return unit.state !== 'in_progress' && runs > 0;
}

export function sendable(unit: Pick<Unit, 'place'>, runs: number, targets: SendTarget[]): boolean {
	return unit.place === 'workbench' && (runs === 0 || targets.length > 1);
}
