import { describe, it, expect } from 'vitest';
import { moveIndex } from './picker';

describe('moveIndex', () => {
	it.each([
		['ArrowDown', 0, 3, 1],
		['ArrowDown', 2, 3, 2],
		['ArrowUp', 2, 3, 1],
		['ArrowUp', 0, 3, 0],
		['Home', 2, 3, 0],
		['End', 0, 3, 2],
		['a', 1, 3, 1],
		['ArrowDown', 0, 0, 0],
		['End', 0, 0, 0]
	])('%s from %i of %i goes to %i', (key, current, count, expected) => {
		expect(moveIndex(current, key, count)).toBe(expected);
	});
});
