import { describe, it, expect } from 'vitest';
import type { GitHubApp, GitHubRepository, GitHubShared, Project } from '#lib/api/types';
import { addable, canConnect, filterRepositories, installLinks, manifest, randomHex, registrationUrl, returned, validOrganisation } from './github';

describe('validOrganisation', () => {
	it.each([
		['acme', true],
		['Acme-Corp', true],
		['a', true],
		['a'.repeat(39), true],
		['a'.repeat(40), false],
		['', false],
		['-acme', false],
		['acme-', false],
		['acme corp', false],
		['acme/settings', false],
		['acme?x=1', false],
		['../acme', false]
	])('%s -> %s', (name, expected) => {
		expect(validOrganisation(name)).toBe(expected);
	});
});

describe('registrationUrl', () => {
	it.each([
		['', 'abc', 'https://github.com/settings/apps/new?state=abc'],
		['acme', 'abc', 'https://github.com/organizations/acme/settings/apps/new?state=abc'],
		['', 'a b&c', 'https://github.com/settings/apps/new?state=a%20b%26c']
	])('%s', (organisation, state, expected) => {
		expect(registrationUrl(organisation, state)).toBe(expected);
	});
});

describe('manifest', () => {
	const built = manifest('https://forgebox.example', 'ab12cd');

	it('names the app after the suffix', () => {
		expect(built.name).toBe('ForgeBox-ab12cd');
	});

	it('returns to the dashboard', () => {
		expect(built.url).toBe('https://forgebox.example');
		expect(built.redirect_url).toBe('https://forgebox.example/github/app');
		expect(built.setup_url).toBe('https://forgebox.example/projects/new');
		expect(built.setup_on_update).toBe(true);
	});

	it('is private and receives no webhook', () => {
		expect(built.public).toBe(false);
		expect(built).not.toHaveProperty('hook_attributes');
		expect(built.default_events).toEqual([]);
	});

	it.each(['http://localhost:3000', 'https://forgebox.example'])('only names addresses of %s', (origin) => {
		const urls = Object.values(manifest(origin, 'ab12cd')).filter(
			(value): value is string => typeof value === 'string' && value.includes('://')
		);
		expect(urls).toHaveLength(3);
		expect(urls.every((url) => url.startsWith(origin))).toBe(true);
	});

	it('asks for the three permissions', () => {
		expect(built.default_permissions).toEqual({
			contents: 'write',
			pull_requests: 'write',
			metadata: 'read'
		});
	});
});

describe('randomHex', () => {
	it('gives two hex digits per byte', () => {
		expect(randomHex(3)).toMatch(/^[0-9a-f]{6}$/);
		expect(randomHex(16)).toMatch(/^[0-9a-f]{32}$/);
	});

	it('does not repeat', () => {
		expect(randomHex(16)).not.toBe(randomHex(16));
	});
});

describe('returned', () => {
	it.each([
		['the code when the state matches', 'code', 'state', 'state', 'code'],
		['nothing when the state differs', 'code', 'other', 'state', null],
		['nothing when no state was issued', 'code', 'state', null, null],
		['nothing without a state', 'code', null, 'state', null],
		['nothing without a code', null, 'state', 'state', null],
		['nothing when both states are missing', 'code', null, null, null]
	])('gives %s', (_name, code, state, expected, result) => {
		expect(returned(code, state, expected)).toBe(result);
	});
});

describe('addable', () => {
	const repo = (name: string): GitHubRepository => ({
		name,
		repository: `https://github.com/${name}.git`,
		private: false
	});
	const project = (repository: string): Project => ({
		id: repository,
		name: repository,
		repository,
		created_by: 'someone',
		created_at: '2026-12-05T00:00:00Z',
		updated_at: '2026-12-05T00:00:00Z'
	});
	const repositories = [repo('acme/billing'), repo('acme/shop')];

	it.each([
		['every repository when there is no project', [], ['acme/billing', 'acme/shop']],
		['those not added yet', [project('https://github.com/acme/shop.git')], ['acme/billing']],
		[
			'nothing when all are added',
			[project('https://github.com/acme/shop.git'), project('https://github.com/acme/billing.git')],
			[]
		],
		['every repository when the projects come from elsewhere', [project('git@example.com:x/y.git')], ['acme/billing', 'acme/shop']]
	])('keeps %s', (_name, projects, expected) => {
		expect(addable(repositories, projects).map((r) => r.name)).toEqual(expected);
	});
});

describe('installLinks', () => {
	const app = (owner: string): GitHubApp => ({
		id: owner,
		name: `forgebox-${owner}`,
		slug: `forgebox-${owner}`,
		owner,
		url: `https://github.com/apps/forgebox-${owner}`,
		install_url: `https://github.com/apps/forgebox-${owner}/installations/new`,
		created_by: 'someone',
		created_at: '2026-12-05T00:00:00Z'
	});
	const shared = (available: boolean): GitHubShared => ({
		available,
		install_url: 'https://github.com/apps/forgebox/installations/new'
	});

	it.each([
		['no shared app and no private app', null, [], []],
		['an unavailable shared app', shared(false), [], []],
		[
			'the shared app',
			shared(true),
			[],
			[{ label: 'Choose repositories on GitHub', href: 'https://github.com/apps/forgebox/installations/new' }]
		],
		[
			'one link per private app',
			null,
			[app('acme'), app('Trystan-SA')],
			[
				{ label: 'Choose repositories for acme', href: 'https://github.com/apps/forgebox-acme/installations/new' },
				{ label: 'Choose repositories for Trystan-SA', href: 'https://github.com/apps/forgebox-Trystan-SA/installations/new' }
			]
		]
	])('lists %s', (_name, sharedApp, apps, expected) => {
		expect(installLinks(sharedApp, apps)).toEqual(expected);
	});
});

describe('canConnect', () => {
	it.each([
		['nothing linked, in a form', false, false, true],
		['nothing linked, in the settings', false, true, true],
		['linked, in a form', true, false, false],
		['linked, in the settings', true, true, true]
	])('%s', (_name, linked, manage, expected) => {
		expect(canConnect(linked, manage)).toBe(expected);
	});
});

describe('filterRepositories', () => {
	const repos: GitHubRepository[] = [
		{ name: 'forgebox', repository: 'Trystan-SA/forgebox', private: false },
		{ name: 'blog', repository: 'Trystan-SA/blog', private: true },
		{ name: 'api', repository: 'acme/forge-api', private: true }
	];

	it.each([
		['an empty query keeps every repository, in order', '', ['forgebox', 'blog', 'api']],
		['a blank query keeps every repository', '   ', ['forgebox', 'blog', 'api']],
		['matches the name, ignoring case', 'BLOG', ['blog']],
		['matches the owner', 'acme', ['api']],
		['matches across the owner and the name', 'sa/for', ['forgebox']],
		['matches a part of the name', 'forge', ['forgebox', 'api']],
		['trims the query', '  blog ', ['blog']],
		['finds nothing', 'zzz', []]
	])('%s', (_name, query, expected) => {
		expect(filterRepositories(repos, query).map((repo) => repo.name)).toEqual(expected);
	});
});
