import type { DevicePollStatus } from '$lib/api/types';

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
