export function accountName(user: { name: string; email: string }): string {
	return user.name || user.email.split('@')[0];
}
