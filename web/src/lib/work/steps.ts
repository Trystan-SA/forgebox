import type { Factory, FactoryLine, Unit, UnitRun } from '#lib/api/types';

export type StepState =
	| 'done'
	| 'running'
	| 'paused'
	| 'starting'
	| 'waiting'
	| 'failed'
	| 'stopped'
	| 'todo';

export interface Step {
	lineId: string;
	name: string;
	state: StepState;
	current: boolean;
	runs: number;
	runId: string;
}

export const STEP_LABELS: Record<StepState, string> = {
	done: 'Done',
	running: 'Running',
	paused: 'Paused',
	starting: 'Starting',
	waiting: 'Waiting',
	failed: 'Failed',
	stopped: 'Stopped',
	todo: 'To come'
};

export const STEP_MARKS: Record<StepState, string> = {
	done: '✓',
	running: '●',
	paused: '‖',
	starting: '…',
	waiting: '?',
	failed: '!',
	stopped: '■',
	todo: '○'
};

function chain(lines: FactoryLine[], origin: string): FactoryLine[] {
	const reached = new Set<string>();
	const open = [origin];
	while (open.length > 0) {
		const id = open.pop();
		const line = lines.find((l) => l.automation_id === id);
		if (!line || reached.has(line.automation_id)) continue;
		reached.add(line.automation_id);
		open.push(...(line.next ?? []));
	}
	const order: FactoryLine[] = [];
	const placed = new Set<string>();
	const free = (line: FactoryLine) =>
		reached.has(line.automation_id) &&
		!placed.has(line.automation_id) &&
		lines.every(
			(before) =>
				!before.next?.includes(line.automation_id) ||
				!reached.has(before.automation_id) ||
				placed.has(before.automation_id)
		);
	for (let next = lines.find(free); next; next = lines.find(free)) {
		order.push(next);
		placed.add(next.automation_id);
	}
	return order;
}

function stateOf(unit: Unit, latest: UnitRun | undefined, current: boolean): StepState {
	if (!current) {
		if (!latest) return 'todo';
		return latest.status === 'succeeded' || latest.status === 'running' ? 'done' : latest.status;
	}
	switch (unit.state) {
		case 'in_progress':
			if (latest?.status !== 'running') return 'starting';
			return latest.paused ? 'paused' : 'running';
		case 'waiting':
			return 'waiting';
		case 'stalled':
			return 'failed';
		case 'rejected':
			return 'stopped';
		default:
			return 'done';
	}
}

export function stepsOf(unit: Unit, runs: UnitRun[], factories: Factory[]): Step[] {
	const factory = factories.find((f) => f.id === unit.factory_id);
	const lines = factory?.lines ?? [];
	const origin = runs[0]?.line_id ?? unit.line_id;
	const listed = chain(lines, origin).map((l) => ({ id: l.automation_id, name: l.name }));
	const nodeOf = (run: UnitRun) => run.exit_id || run.line_id;
	for (const run of runs) {
		if (!listed.some((l) => l.id === nodeOf(run))) {
			listed.push({ id: nodeOf(run), name: run.line_name });
		}
	}
	const here = unit.node_id || unit.line_id;
	const exit = factory?.exits?.find((e) => e.id === unit.node_id);
	if (exit && !listed.some((l) => l.id === exit.id)) {
		listed.push({ id: exit.id, name: exit.name });
	}
	const at = unit.place === 'factory' ? listed.findIndex((l) => l.id === here) : -1;
	return listed.map((node, index) => {
		const own = runs.filter((run) => nodeOf(run) === node.id);
		const latest = own.at(-1);
		const current = index === at;
		const after = at >= 0 && index > at;
		return {
			lineId: node.id,
			name: node.name,
			state: after ? 'todo' : stateOf(unit, latest, current),
			current,
			runs: own.length,
			runId: latest?.id ?? ''
		};
	});
}
