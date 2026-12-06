import { describe, it, expect } from 'vitest';
import type { UserRole } from '#lib/api/types';
import { tabFromQuery, tabsFor } from './settingsTabs';

describe('tabsFor', () => {
	it.each([
		['admin', true],
		['manager', true],
		['user', false],
		[null, false]
	])('%s sees the projects and github tabs: %s', (role, expected) => {
		const keys = tabsFor(role as UserRole | null).map((tab) => tab.key);
		expect(keys.includes('projects')).toBe(expected);
		expect(keys.includes('github')).toBe(expected);
		expect(keys[0]).toBe('general');
	});
});

describe('tabFromQuery', () => {
	it.each([
		['team', 'user', 'team'],
		['projects', 'admin', 'projects'],
		['projects', 'user', 'general'],
		['github', 'admin', 'github'],
		['github', 'manager', 'github'],
		['github', 'user', 'general'],
		['nope', 'admin', 'general'],
		[null, 'admin', 'general']
	])('%s for %s opens %s', (value, role, expected) => {
		expect(tabFromQuery(value, role as UserRole)).toBe(expected);
	});
});
