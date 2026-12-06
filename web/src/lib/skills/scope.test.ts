import { describe, expect, it } from 'vitest';
import type { SkillScope } from '#lib/api/types';
import { deleteMessage, scopeChange } from './scope';

describe('scopeChange', () => {
	it.each<[SkillScope, SkillScope, number, string, number, string | null]>([
		['personal', 'personal', 0, 'none', 0, null],
		['project', 'project', 4, 'none', 0, null],
		['personal', 'project', 0, 'share', 0, null],
		['project', 'personal', 0, 'unshare', 0, null],
		['project', 'personal', 1, 'unshare', 1, 'Switching to Only me removes it from the 1 line that uses it.'],
		['project', 'personal', 2, 'unshare', 2, 'Switching to Only me removes it from the 2 lines that use it.']
	])('%s to %s with %i lines', (from, to, lines, action, removed, warning) => {
		expect(scopeChange(from, to, lines)).toEqual({ action, removedFromLines: removed, warning });
	});
});

describe('deleteMessage', () => {
	it.each<[number, string]>([
		[0, 'Delete pr-review? This cannot be undone.'],
		[1, 'Delete pr-review? It is removed from the 1 line that uses it. This cannot be undone.'],
		[3, 'Delete pr-review? It is removed from the 3 lines that use it. This cannot be undone.']
	])('with %i lines', (lines, message) => {
		expect(deleteMessage({ name: 'pr-review', scope: 'project' }, lines)).toBe(message);
	});
});
