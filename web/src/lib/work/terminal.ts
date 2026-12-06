import { describeError } from './errors';

export const MIN_SIZE = 1;
export const MAX_SIZE = 1000;

export type ServerFrame =
	| { type: 'auth_ok' }
	| { type: 'exit'; code: number }
	| { type: 'unreadable'; reason: string };

export function terminalUrl(
	location: { protocol: string; host: string },
	sessionId: string,
	terminalId: string
): string {
	const scheme = location.protocol === 'https:' ? 'wss:' : 'ws:';
	return `${scheme}//${location.host}/api/v1/workbench/sessions/${sessionId}/terminals/${terminalId}`;
}

export function authFrame(token: string): string {
	return JSON.stringify({ type: 'auth', payload: { token } });
}

function clamp(n: number): number {
	if (!Number.isFinite(n)) return MIN_SIZE;
	return Math.min(MAX_SIZE, Math.max(MIN_SIZE, Math.round(n)));
}

export function clampSize(cols: number, rows: number): { cols: number; rows: number } {
	return { cols: clamp(cols), rows: clamp(rows) };
}

export function resizeFrame(cols: number, rows: number): string {
	return JSON.stringify({ type: 'resize', payload: clampSize(cols, rows) });
}

export function parseServerFrame(text: string): ServerFrame {
	let value: unknown;
	try {
		value = JSON.parse(text);
	} catch (err) {
		return { type: 'unreadable', reason: describeError(err) };
	}
	if (typeof value !== 'object' || value === null) return { type: 'unreadable', reason: 'not an object' };
	const frame = value as { type?: unknown; payload?: { code?: unknown } };
	if (frame.type === 'auth_ok') return { type: 'auth_ok' };
	if (frame.type === 'exit') {
		return typeof frame.payload?.code === 'number'
			? { type: 'exit', code: frame.payload.code }
			: { type: 'unreadable', reason: 'exit without a code' };
	}
	return { type: 'unreadable', reason: `unknown type "${String(frame.type)}"` };
}

export function closeMessage(code: number): string {
	if (code === 4001) return 'Not signed in.';
	if (code === 4004) return 'Terminal not available.';
	return 'Connection lost.';
}
