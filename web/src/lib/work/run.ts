import type { RunStatus, Unit, UnitRun, UnitState } from '#lib/api/types';
import { stateLabel } from '#lib/work/units';

const STATUS_LABELS: Record<RunStatus, string> = {
	running: 'Running',
	succeeded: 'Succeeded',
	failed: 'Failed',
	stopped: 'Stopped'
};

const FOLLOW_WITHIN = 24;

export function runStatusLabel(status: RunStatus): string {
	return STATUS_LABELS[status];
}

export function tokensLabel(count: number): string {
	const short = (value: number) => String(Math.round(value * 10) / 10);
	if (count < 1000) return String(count);
	if (count < 1_000_000) return `${short(count / 1000)}k`;
	return `${short(count / 1_000_000)}M`;
}

export function runTokens(run: UnitRun): number {
	return run.input_tokens + run.cache_read_tokens + run.cache_write_tokens + run.output_tokens;
}

function percent(share: number): string {
	const points = Math.round(share * 100);
	return points < 1 ? '< 1%' : `${points}%`;
}

function listPrice(cost: number): string {
	if (cost > 0 && cost < 0.01) return '< $0.01';
	return `$${cost.toFixed(2)}`;
}

function quotaWindows(run: UnitRun) {
	const windows = [
		{ window: run.quota?.five_hour, short: '5 h', long: 'Session (5 h)' },
		{ window: run.quota?.seven_day, short: 'week', long: 'Week' }
	];
	return windows.flatMap(({ window, ...names }) => (window ? [{ ...window, ...names }] : []));
}

export function costLabel(run: UnitRun): string | null {
	const windows = quotaWindows(run);
	if (windows.length) return windows.map((w) => `${percent(w.spent)} of ${w.short}`).join(' · ');
	if (run.cost_usd === null) return run.status === 'running' ? null : 'Unknown';
	return listPrice(run.cost_usd);
}

export function apiPrice(run: UnitRun): { label: string; billed: boolean } {
	const missing = run.status === 'running' ? '—' : 'Unknown';
	return {
		label: run.cost_usd === null ? missing : listPrice(run.cost_usd),
		billed: quotaWindows(run).length === 0
	};
}

export function costNote(run: UnitRun): string {
	if (run.cost_usd === null)
		return run.status === 'running'
			? 'Claude Code reports the cost when the run ends.'
			: 'Claude Code reports the cost only when a run ends, and this run did not report one.';
	const source = 'Claude Code computes it from the tokens at the list price of each model.';
	return quotaWindows(run).length ? `${source} A subscription is not billed this amount.` : source;
}

export function limitUsage(run: UnitRun): { label: string; spent: string; used: string }[] {
	return quotaWindows(run).map((w) => ({
		label: w.long,
		spent: percent(w.spent),
		used: `${Math.round(w.used * 100)}% used`
	}));
}

export function tokenDetail(run: UnitRun): string {
	return [
		['input', run.input_tokens],
		['cache write', run.cache_write_tokens],
		['cache read', run.cache_read_tokens],
		['output', run.output_tokens]
	]
		.map(([name, count]) => `${tokensLabel(Number(count))} ${name}`)
		.join(' · ');
}

export function contextShare(run: UnitRun): number | null {
	if (!run.context_window) return null;
	return Math.min(100, Math.round((run.context_tokens / run.context_window) * 100));
}

const NEARLY_FULL = 80;

export function contextNearlyFull(share: number | null): boolean {
	return share !== null && share >= NEARLY_FULL;
}

export function contextLabel(run: UnitRun): string {
	if (!run.context_tokens) return '—';
	const share = contextShare(run);
	if (share === null) return tokensLabel(run.context_tokens);
	const unit = run.context_window < 1_000_000 ? 1000 : 1_000_000;
	const used = (run.context_tokens / unit).toFixed(2);
	return `${used}/${tokensLabel(run.context_window)} (${share}%)`;
}

export function durationLabel(run: UnitRun, now: number): string {
	const end = run.ended_at ? Date.parse(run.ended_at) : now;
	const seconds = Math.max(0, Math.floor((end - Date.parse(run.started_at)) / 1000));
	if (seconds < 60) return `${seconds} s`;
	const minutes = Math.floor(seconds / 60);
	if (minutes < 60) return `${minutes} min ${seconds % 60} s`;
	return `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

export function shouldPoll(state: UnitState, runs: UnitRun[]): boolean {
	return state === 'in_progress' || runs.some((run) => run.status === 'running');
}

export function atBottom(box: { scrollTop: number; clientHeight: number; scrollHeight: number }): boolean {
	return box.scrollHeight - box.scrollTop - box.clientHeight <= FOLLOW_WITHIN;
}

export function journalMoved(before: UnitRun[], after: UnitRun[]): boolean {
	const mark = (runs: UnitRun[]) =>
		runs.map((r) => [r.id, r.status, r.paused, r.activity, r.turns, r.tool_calls, r.output_tokens].join('|')).join();
	return mark(before) !== mark(after);
}

export type Tone = 'running' | 'success' | 'warning' | 'error' | 'neutral';

const STATE_TONES: Record<UnitState, Tone> = {
	'': 'neutral',
	in_progress: 'neutral',
	waiting: 'warning',
	stalled: 'warning',
	rejected: 'error',
	done: 'success'
};

export function headline(
	unit: Pick<Unit, 'state' | 'line_id'>,
	latest: UnitRun | null
): { label: string; tone: Tone; model: string } {
	const running = unit.state === 'in_progress' && latest?.status === 'running';
	return {
		label: running ? (latest.paused ? 'Paused' : runStatusLabel('running')) : stateLabel(unit.state),
		tone: running ? (latest.paused ? 'warning' : 'running') : STATE_TONES[unit.state],
		model: latest && latest.line_id === unit.line_id ? latest.model : ''
	};
}

export function runError(run: UnitRun, reason: string): string {
	return run.error === reason ? '' : run.error;
}

export function runsPerStep(runs: UnitRun[]): { line_id: string; name: string; count: number }[] {
	const steps = new Map<string, { line_id: string; name: string; count: number }>();
	for (const { line_id, line_name } of runs) {
		const count = (steps.get(line_id)?.count ?? 0) + 1;
		steps.set(line_id, { line_id, name: line_name, count });
	}
	return [...steps.values()];
}
