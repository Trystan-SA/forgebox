import { ApiError } from '#lib/api/error';
import type {
	WorkbenchActivity,
	WorkbenchKind,
	WorkbenchTerminal,
	WorkbenchTerminalKind
} from '#lib/api/types';

export const TERMINALS_POLL_MS = 2000;

const KIND_LABELS: Record<WorkbenchTerminalKind, string> = {
	shell: 'Shell',
	copilot: 'Copilot',
	claude: 'Claude'
};

const ACTIVITY_LABELS: Record<WorkbenchActivity, string> = {
	working: 'Working',
	waiting: 'Waiting for you'
};

export function kindLabel(kind: WorkbenchTerminalKind): string {
	return KIND_LABELS[kind];
}

export function activityLabel(activity: WorkbenchActivity): string {
	return ACTIVITY_LABELS[activity];
}

export function chosenTerminal(
	terminals: WorkbenchTerminal[],
	wanted: string | null
): WorkbenchTerminal | null {
	return terminals.find((t) => t.id === wanted) ?? terminals[0] ?? null;
}

export function defaultKind(kinds: WorkbenchKind[]): WorkbenchTerminalKind {
	return kinds.find((offered) => offered.kind !== 'shell')?.kind ?? 'shell';
}

const SIGN_IN_NOTICES: Record<WorkbenchTerminalKind, string | null> = {
	shell: null,
	copilot: 'Connect GitHub in Settings, under GitHub.',
	claude: 'Sign in with your Claude subscription: type /login in this terminal.'
};

export function signInNotice(
	kinds: WorkbenchKind[],
	kind: WorkbenchTerminalKind
): string | null {
	const offered = kinds.find((k) => k.kind === kind);
	return offered && !offered.connected ? SIGN_IN_NOTICES[kind] : null;
}

export function sessionChanged(err: unknown): boolean {
	return err instanceof ApiError && err.status === 409;
}

export function needsDefault(terminals: WorkbenchTerminal[]): boolean {
	return terminals.length === 0;
}

export function terminalsPollDelay(ready: boolean): number | null {
	return ready ? TERMINALS_POLL_MS : null;
}

export interface TerminalName {
	label: string;
	rank: string;
	full: string;
}

export function terminalNames(terminals: WorkbenchTerminal[]): Record<string, TerminalName> {
	const labelOf = (t: WorkbenchTerminal) => t.command || kindLabel(t.kind);
	const total = new Map<string, number>();
	for (const t of terminals) total.set(labelOf(t), (total.get(labelOf(t)) ?? 0) + 1);
	const seen = new Map<string, number>();
	const names: Record<string, TerminalName> = {};
	for (const t of terminals) {
		const label = labelOf(t);
		const place = (seen.get(label) ?? 0) + 1;
		seen.set(label, place);
		const rank = (total.get(label) ?? 0) > 1 ? String(place) : '';
		names[t.id] = { label, rank, full: rank ? `${label} ${rank}` : label };
	}
	return names;
}
