import { describe, it, expect } from 'vitest';
import { SESSION_KEYS, forgetSession, readStoredUser, shouldSignOut } from './session';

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

describe('readStoredUser', () => {
	const user = {
		id: 'u1',
		name: 'Ada',
		email: 'ada@example.com',
		role: 'admin',
		created_at: '2026-01-01T00:00:00Z'
	};

	it.each([
		['nothing stored', null, { kind: 'none' }],
		['a stored user', JSON.stringify(user), { kind: 'user', user }],
		['a number', '42', { kind: 'unreadable', reason: 'not a user' }],
		['null', 'null', { kind: 'unreadable', reason: 'not a user' }],
		['an object without id', '{"name":"Ada"}', { kind: 'unreadable', reason: 'not a user' }]
	])('%s', (_name, raw, expected) => {
		expect(readStoredUser(raw)).toEqual(expected);
	});

	it('gives the parser reason for text that is not JSON', () => {
		const read = readStoredUser('{broken');
		expect(read.kind).toBe('unreadable');
		expect(read.kind === 'unreadable' && read.reason.length > 0).toBe(true);
	});
});
