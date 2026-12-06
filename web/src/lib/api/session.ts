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
