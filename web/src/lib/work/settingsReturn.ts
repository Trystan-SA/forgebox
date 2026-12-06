const FALLBACK = '/factory';

let last: string | null = null;

function isSettings(url: URL): boolean {
	return url.pathname === '/settings' || url.pathname.startsWith('/settings/');
}

export function rememberLocation(url: URL): void {
	if (isSettings(url)) return;
	last = `${url.pathname}${url.search}${url.hash}`;
}

export function closeTarget(): string {
	return last ?? FALLBACK;
}

export function resetLocation(): void {
	last = null;
}
