import type { DevicePollStatus } from '#lib/api/types';

export const SLOW_DOWN_MS = 5000;

const MIN_INTERVAL = 1;

export function nextInterval(status: DevicePollStatus, interval: number): number {
	return status === 'slow_down' ? interval + SLOW_DOWN_MS / 1000 : interval;
}

export function pollDelay(interval: number): number {
	return Math.max(interval, MIN_INTERVAL) * 1000;
}

export function endsWait(status: DevicePollStatus): boolean {
	return status !== 'pending' && status !== 'slow_down';
}

export function statusMessage(status: DevicePollStatus): string | null {
	if (status === 'expired') return 'The code expired. Try again.';
	if (status === 'denied') return 'Access was denied. Try again.';
	return null;
}

export function expiryMinutes(expiresIn: number): number {
	return Math.max(Math.ceil(expiresIn / 60), 1);
}

export const MAX_FAILURES = 3;

export interface Wait {
	interval: number;
	failures: number;
}

export type Step =
	| { kind: 'wait'; wait: Wait }
	| { kind: 'connected' }
	| { kind: 'stop'; message: string | null };

export function afterAnswer(status: DevicePollStatus, wait: Wait): Step {
	if (status === 'connected') return { kind: 'connected' };
	if (endsWait(status)) return { kind: 'stop', message: statusMessage(status) };
	return { kind: 'wait', wait: { interval: nextInterval(status, wait.interval), failures: 0 } };
}

export function afterFailure(wait: Wait, reason: string): Step {
	const failures = wait.failures + 1;
	if (failures >= MAX_FAILURES) {
		return { kind: 'stop', message: `GitHub is not answering: ${reason}. Try again.` };
	}
	return { kind: 'wait', wait: { interval: wait.interval, failures } };
}
