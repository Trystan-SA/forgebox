export const FIRST_DELAY_MS = 1_000;
export const MAX_DELAY_MS = 5_000;

export function nextDelay(current: number): number {
	return Math.min(current * 2, MAX_DELAY_MS);
}
