import { describe, it, expect } from 'vitest';
import type { UserRole } from '#lib/api/types';
import { githubNotice } from './githubStatus';

describe('githubNotice', () => {
	it.each([
		['admin', true, null, 0, 'connect'],
		['manager', true, null, 0, 'connect'],
		['user', true, null, 0, null],
		[null, true, null, 0, null],
		['admin', true, null, 1, null],
		['admin', false, null, 0, null],
		['admin', true, 'boom', 0, 'not-loaded'],
		['user', true, 'boom', 0, null],
		['admin', true, 'boom', 2, 'not-loaded']
	])('%s, loaded %s, error %s, %s connections: %s', (role, loaded, error, count, expected) => {
		expect(githubNotice(role as UserRole | null, { loaded, error, connections: count })).toBe(expected);
	});
});
