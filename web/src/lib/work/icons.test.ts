import { describe, expect, it } from 'vitest';
import type { Automation } from '#lib/api/types';
import { choices } from './canvas';
import { ENTRY_KINDS, EXIT_KINDS } from './draft';
import { ICONS, iconKey } from './icons';

describe('icons', () => {
	it.each([
		...['Input', 'Agent', 'Output'],
		...ENTRY_KINDS.map((k) => k.kind),
		...EXIT_KINDS.map((k) => k.kind),
		'workflow',
		'script',
		'agent',
		'router'
	])('has a drawing for %s', (key) => {
		expect(ICONS[key as keyof typeof ICONS]).toMatch(/^M/);
	});

	it('draws every choice of the menu with its own icon', () => {
		const list = choices([{ id: 'a1', name: 'Review' } as Automation]);
		const keys = list.map((c) => iconKey(c.addition));
		expect(keys).toEqual([
			'manual', 'github', 'linear', 'notion', 'sentry',
			'agent', 'script', 'router', 'workflow',
			'message', 'merge', 'pull_request'
		]);
		expect(new Set(keys.map((k) => ICONS[k])).size).toBe(keys.length);
	});
});
