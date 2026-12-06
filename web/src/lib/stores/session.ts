import { goto } from '$app/navigation';
import { auth } from '#lib/stores/auth';
import { resetLocation } from '#lib/work/settingsReturn';

export async function signOut(): Promise<void> {
	auth.logout();
	resetLocation();
	await goto('/login');
}
