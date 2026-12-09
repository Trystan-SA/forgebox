import { describe, expect, it } from 'vitest';
import { latest } from './latest';

describe('latest', () => {
	it('is current until a newer call begins', () => {
		const begin = latest();
		const first = begin();
		expect(first()).toBe(true);
		const second = begin();
		expect(first()).toBe(false);
		expect(second()).toBe(true);
	});

	it('keeps independent guards apart', () => {
		const a = latest();
		const b = latest();
		const fromA = a();
		b();
		b();
		expect(fromA()).toBe(true);
	});
});
