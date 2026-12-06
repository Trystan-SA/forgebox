export function shouldSignOut(status: number, hadToken: boolean, path: string): boolean {
	return status === 401 && hadToken && path !== '/auth/login';
}
