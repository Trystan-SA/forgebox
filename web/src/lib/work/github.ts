import type { GitHubApp, GitHubRepository, GitHubShared, Project } from '#lib/api/types';

export const STATE_KEY = 'forgebox_github_state';

const ORGANISATION = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?$/;

export interface Manifest {
	name: string;
	url: string;
	redirect_url: string;
	setup_url: string;
	setup_on_update: boolean;
	public: boolean;
	default_events: string[];
	default_permissions: Record<string, 'read' | 'write'>;
}

export function validOrganisation(name: string): boolean {
	return ORGANISATION.test(name);
}

export function registrationUrl(organisation: string, state: string): string {
	const owner = organisation === '' ? '' : `organizations/${organisation}/`;
	return `https://github.com/${owner}settings/apps/new?state=${encodeURIComponent(state)}`;
}

export function manifest(origin: string, suffix: string): Manifest {
	return {
		name: `ForgeBox-${suffix}`,
		url: origin,
		redirect_url: `${origin}/github/app`,
		setup_url: `${origin}/projects/new`,
		setup_on_update: true,
		public: false,
		default_events: [],
		default_permissions: { contents: 'write', pull_requests: 'write', metadata: 'read' }
	};
}

export function randomHex(bytes: number): string {
	const values = crypto.getRandomValues(new Uint8Array(bytes));
	return Array.from(values, (value) => value.toString(16).padStart(2, '0')).join('');
}

export function returned(code: string | null, state: string | null, expected: string | null): string | null {
	return code && state && state === expected ? code : null;
}

export function addable(repositories: GitHubRepository[], projects: Project[]): GitHubRepository[] {
	const added = new Set(projects.map((project) => project.repository));
	return repositories.filter((repo) => !added.has(repo.repository));
}

export interface InstallLink {
	label: string;
	href: string;
}

export function installLinks(shared: GitHubShared | null, apps: GitHubApp[]): InstallLink[] {
	if (shared?.available) {
		return [{ label: 'Choose repositories on GitHub', href: shared.install_url }];
	}
	return apps.map((app) => ({ label: `Choose repositories for ${app.owner}`, href: app.install_url }));
}

export function canConnect(linked: boolean, manage: boolean): boolean {
	return manage || !linked;
}

export function filterRepositories(repositories: GitHubRepository[], query: string): GitHubRepository[] {
	const needle = query.trim().toLowerCase();
	if (needle === '') return repositories;
	return repositories.filter((repo) => repo.repository.toLowerCase().includes(needle));
}
