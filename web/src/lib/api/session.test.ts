import { describe, it, expect } from 'vitest';
import { SESSION_KEYS, forgetSession, shouldSignOut } from './session';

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

describe('forgetSession', () => {
	it('forgets the token and the user, then goes to sign-in, in that order', () => {
		const calls: string[] = [];
		forgetSession(
			{ removeItem: (key) => calls.push(`remove ${key}`) },
			(path) => calls.push(`go ${path}`)
		);
		expect(calls).toEqual(['remove forgebox_token', 'remove forgebox_user', 'go /login']);
	});

	it('forgets the keys the sign-in stores', () => {
		expect(SESSION_KEYS).toEqual(['forgebox_token', 'forgebox_user']);
	});
});
