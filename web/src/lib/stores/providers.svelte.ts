import { listProviders } from '#lib/api/client';
import type { Provider } from '#lib/api/types';
import { pushToast } from '#lib/stores/toasts.svelte';
import { extendStreak, failureMessage, NO_STREAK } from '#lib/work/errors';

type State = {
	providers: Provider[];
	loaded: boolean;
	loading: boolean;
	error: string | null;
};

export const providersStore = $state<State>({
	providers: [],
	loaded: false,
	loading: false,
	error: null
});

export const PROVIDERS_NOT_LOADED = 'Providers not loaded';

let inflight: Promise<void> | null = null;
let streak = NO_STREAK;

async function fetchProviders(): Promise<void> {
	providersStore.loading = true;
	try {
		providersStore.providers = await listProviders();
		providersStore.loaded = true;
		providersStore.error = null;
		streak = NO_STREAK;
	} catch (err) {
		const message = failureMessage(PROVIDERS_NOT_LOADED, err);
		providersStore.error = message;
		const next = extendStreak(streak);
		streak = next.streak;
		if (next.toast) pushToast(message, 'error', 5000);
	} finally {
		providersStore.loading = false;
	}
}

export function loadProviders(): Promise<void> {
	if (inflight) return inflight;
	const run = fetchProviders().finally(() => {
		if (inflight === run) inflight = null;
	});
	inflight = run;
	return run;
}

export function refreshProviders(): Promise<void> {
	inflight = null;
	return loadProviders();
}

export function forgetProvider(id: string): void {
	providersStore.providers = providersStore.providers.filter((p) => p.id !== id);
}
