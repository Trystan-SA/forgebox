import { describe, it, expect } from 'vitest';
import { shouldSignOut } from './session';

describe('shouldSignOut', () => {
	it.each([
		['a refused token', 401, true, '/github/connections', true],
		['a refused token on any route', 401, true, '/projects', true],
		['a wrong password', 401, true, '/auth/login', false],
		['no token was sent', 401, false, '/github/connections', false],
		['a forbidden role', 403, true, '/github/connections', false],
		['a server error', 500, true, '/github/connections', false],
		['a success', 200, true, '/github/connections', false]
	])('%s', (_name, status, hadToken, path, expected) => {
		expect(shouldSignOut(status, hadToken, path)).toBe(expected);
	});
});
