import { getGitHubShared, listGitHubApps, listGitHubConnections } from '#lib/api/client';
import type { GitHubApp, GitHubConnection, GitHubShared } from '#lib/api/types';
import { pushToast } from '#lib/stores/toasts.svelte';
import { extendStreak, failureMessage, NO_STREAK } from '#lib/work/errors';

type State = {
	apps: GitHubApp[];
	connections: GitHubConnection[];
	shared: GitHubShared | null;
	loaded: boolean;
	loading: boolean;
	error: string | null;
};

export const githubStore = $state<State>({
	apps: [],
	connections: [],
	shared: null,
	loaded: false,
	loading: false,
	error: null
});

export const GITHUB_NOT_LOADED = 'GitHub not loaded';

let inflight: Promise<void> | null = null;
let streak = NO_STREAK;

async function fetchGitHub(): Promise<void> {
	githubStore.loading = true;
	try {
		const [shared, apps, connections] = await Promise.all([
			getGitHubShared(),
			listGitHubApps(),
			listGitHubConnections()
		]);
		githubStore.shared = shared;
		githubStore.apps = apps;
		githubStore.connections = connections;
		githubStore.loaded = true;
		githubStore.error = null;
		streak = NO_STREAK;
	} catch (err) {
		const message = failureMessage(GITHUB_NOT_LOADED, err);
		githubStore.error = message;
		const next = extendStreak(streak);
		streak = next.streak;
		if (next.toast) pushToast(message, 'error', 5000);
	} finally {
		githubStore.loading = false;
	}
}

export function loadGitHub(): Promise<void> {
	if (githubStore.loaded) return Promise.resolve();
	if (inflight) return inflight;
	const run = fetchGitHub().finally(() => {
		if (inflight === run) inflight = null;
	});
	inflight = run;
	return run;
}

export function refreshGitHub(): Promise<void> {
	inflight = null;
	const run = fetchGitHub().finally(() => {
		if (inflight === run) inflight = null;
	});
	inflight = run;
	return run;
}
