import type { RunStatus, UnitRun, UnitState } from '#lib/api/types';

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

export function costLabel(run: UnitRun): string {
	if (run.cost_usd === null) return run.status === 'running' ? 'At the end' : 'Unknown';
	if (run.cost_usd > 0 && run.cost_usd < 0.01) return '< $0.01';
	return `$${run.cost_usd.toFixed(2)}`;
}

export function contextShare(run: UnitRun): number | null {
	if (!run.context_window) return null;
	return Math.min(100, Math.round((run.context_tokens / run.context_window) * 100));
}

export function contextLabel(run: UnitRun): string {
	if (!run.context_tokens) return '—';
	const used = tokensLabel(run.context_tokens);
	const share = contextShare(run);
	return share === null ? used : `${used} of ${tokensLabel(run.context_window)} (${share}%)`;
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
		runs.map((r) => [r.id, r.status, r.activity, r.turns, r.tool_calls].join('|')).join();
	return mark(before) !== mark(after);
}
