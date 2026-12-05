import { describe, it, expect } from 'vitest';
import { FIRST_DELAY_MS, MAX_DELAY_MS, nextDelay } from './backoff';

describe('nextDelay', () => {
	it.each([
		[1_000, 2_000],
		[2_000, 4_000],
		[4_000, 5_000],
		[5_000, 5_000]
	])('%i -> %i', (current, expected) => {
		expect(nextDelay(current)).toBe(expected);
	});

	it('never passes the cap from the first delay', () => {
		let delay = FIRST_DELAY_MS;
		for (let i = 0; i < 10; i++) delay = nextDelay(delay);
		expect(delay).toBe(MAX_DELAY_MS);
	});
});
