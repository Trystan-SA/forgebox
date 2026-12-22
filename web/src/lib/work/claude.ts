import type { Factory, WorkbenchTerminals } from '#lib/api/types';
import type { UnitStatus } from '#lib/work/session';

export const CLAUDE_EVERY = 30_000;

export interface ClaudeState {
	signedIn: boolean | null;
	error: string | null;
}

export type ClaudeNotice = 'connect' | 'not-checked' | null;

export function usesClaude(factories: Factory[]): boolean {
	return factories.some((f) => (f.lines ?? []).some((l) => l.kind === 'agent' && l.harness === 'claude_code'));
}

export function claudeNotice(needed: boolean, state: ClaudeState): ClaudeNotice {
	if (!needed) return null;
	if (state.error) return 'not-checked';
	return state.signedIn === false ? 'connect' : null;
}

export interface Connecting {
	worker: boolean;
	loaded: boolean;
	status: UnitStatus;
	bench: WorkbenchTerminals | null;
}

export type ConnectStep =
	| { do: 'create' | 'wait' | 'start' | 'open' | 'none' }
	| { do: 'show'; terminal: string };

export function connectStep({ worker, loaded, status, bench }: Connecting): ConnectStep {
	if (!worker) return { do: 'create' };
	if (!loaded || status === 'starting') return { do: 'wait' };
	if (status !== 'ready') return { do: 'start' };
	if (!bench || bench.terminals.length === 0) return { do: 'wait' };
	const open = bench.terminals.find((t) => t.kind === 'claude');
	if (open) return { do: 'show', terminal: open.id };
	return { do: bench.kinds.some((k) => k.kind === 'claude') ? 'open' : 'none' };
}

export function onceEach() {
	const taken = new Set<string>();
	return {
		take(step: string): boolean {
			if (taken.has(step)) return false;
			taken.add(step);
			return true;
		},
		reset: () => taken.clear()
	};
}
