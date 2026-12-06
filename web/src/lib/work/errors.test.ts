import { describe, it, expect } from 'vitest';
import { errorTitle } from './errors';

describe('errorTitle', () => {
	it.each([
		[404, 'Page not found'],
		[403, 'Not allowed'],
		[500, 'Something went wrong'],
		[502, 'Something went wrong'],
		[0, 'Something went wrong']
	])('%i -> %s', (status, expected) => {
		expect(errorTitle(status)).toBe(expected);
	});
});
