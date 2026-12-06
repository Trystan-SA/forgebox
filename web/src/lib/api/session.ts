import type { User } from './types';
import { describeError } from '#lib/work/errors';

export type StoredUser =
	| { kind: 'none' }
	| { kind: 'user'; user: User }
	| { kind: 'unreadable'; reason: string };

export function readStoredUser(raw: string | null): StoredUser {
	if (raw === null) return { kind: 'none' };
	let parsed: unknown;
	try {
		parsed = JSON.parse(raw);
	} catch (err) {
		return { kind: 'unreadable', reason: describeError(err) };
	}
	if (typeof parsed !== 'object' || parsed === null || typeof (parsed as { id?: unknown }).id !== 'string') {
		return { kind: 'unreadable', reason: 'not a user' };
	}
	return { kind: 'user', user: parsed as User };
}

export function shouldSignOut(status: number, hadToken: boolean, path: string): boolean {
	return status === 401 && hadToken && path !== '/auth/login';
}

export const SESSION_KEYS = ['forgebox_token', 'forgebox_user'];

export function forgetSession(
	storage: Pick<Storage, 'removeItem'>,
	go: (path: string) => void
): void {
	for (const key of SESSION_KEYS) storage.removeItem(key);
	go('/login');
}
