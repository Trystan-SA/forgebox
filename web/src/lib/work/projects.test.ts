import { describe, it, expect } from 'vitest';
import type { Project } from '#lib/api/types';
import type { UserRole } from '#lib/api/types';
import { canAddProject, pickProject, repositoryLabel } from './projects';

function project(id: string): Project {
	return {
		id,
		name: id,
		repository: `https://example.com/${id}.git`,
		created_by: 'someone',
		created_at: '2026-12-05T00:00:00Z',
		updated_at: '2026-12-05T00:00:00Z'
	};
}

describe('pickProject', () => {
	const projects = [project('a'), project('b')];

	it.each([
		['the remembered project', projects, 'b', 'b'],
		['the oldest when none is remembered', projects, null, 'a'],
		['the oldest when the remembered one is gone', projects, 'gone', 'a'],
		['nothing when there is no project', [], 'a', undefined]
	])('picks %s', (_name, list, remembered, expected) => {
		expect(pickProject(list, remembered)?.id).toBe(expected);
	});
});

describe('canAddProject', () => {
	it.each<[string, UserRole | null | undefined, boolean]>([
		['an administrator', 'admin', true],
		['a manager', 'manager', true],
		['a user', 'user', false],
		['nobody signed in', null, false],
		['an unknown role', undefined, false],
		['a viewer', 'viewer' as UserRole, false],
		['a role never seen', 'owner' as UserRole, false]
	])('is %s -> %s', (_name, role, expected) => {
		expect(canAddProject(role)).toBe(expected);
	});
});

describe('repositoryLabel', () => {
	it.each([
		['https://github.com/acme/billing.git', 'acme/billing'],
		['https://github.com/acme/billing', 'acme/billing'],
		['https://github.com/acme/billing/', 'acme/billing'],
		['git@github.com:acme/billing.git', 'acme/billing'],
		['ssh://git@example.com/team/sub/app.git', 'sub/app'],
		['billing', 'billing'],
		['', '']
	])('labels %s as %s', (address, expected) => {
		expect(repositoryLabel(address)).toBe(expected);
	});
});
