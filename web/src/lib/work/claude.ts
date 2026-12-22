import type { Factory } from '#lib/api/types';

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

export interface ConnectForm {
	pasting: boolean;
	value: string;
	url: string;
	busy: boolean;
}

export function canConnect({ pasting, value, url, busy }: ConnectForm): boolean {
	return !busy && value.trim() !== '' && (pasting || url !== '');
}

export function connectionText(state: ClaudeState): string {
	if (state.error) return state.error;
	if (state.signedIn === null) return 'Loading';
	return state.signedIn ? 'Connected' : 'Not connected';
}
