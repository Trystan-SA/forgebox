import { describe, expect, it } from 'vitest';
import type { Skill, SkillScope } from '#lib/api/types';
import { choose, clampActive, flatEntries, moveActive, optionId, pickerEntries } from './picker';

function skill(name: string, scope: SkillScope): Skill {
	return {
		id: `id-${name}`,
		project_id: 'p1',
		name,
		description: `About ${name}`,
		scope,
		owner: '',
		created_by: '',
		created_at: '',
		updated_at: ''
	};
}

const skills = [
	skill('test-helper', 'personal'),
	skill('test-first', 'project'),
	skill('api', 'project'),
	skill('scratch', 'personal')
];

describe('pickerEntries', () => {
	it('puts project skills first, then personal, each by name', () => {
		const names = flatEntries(pickerEntries(skills, [], '', 'workbench')).map((e) => e.skill.name);
		expect(names).toEqual(['api', 'test-first', 'scratch', 'test-helper']);
	});

	it.each<[string, string, boolean]>([
		['factory', 'personal', true],
		['factory', 'project', false],
		['workbench', 'personal', false],
		['workbench', 'project', false]
	])('in %s a %s skill is disabled: %s', (use, scope, disabled) => {
		const entries = flatEntries(pickerEntries(skills, [], '', use as 'factory' | 'workbench'));
		const entry = entries.find((e) => e.skill.scope === scope);
		expect(entry?.disabled).toBe(disabled);
	});

	it('hides the skills already taken', () => {
		const names = flatEntries(pickerEntries(skills, ['id-api'], '', 'factory')).map((e) => e.skill.name);
		expect(names).not.toContain('api');
	});

	it('filters on the query', () => {
		const names = flatEntries(pickerEntries(skills, [], 'test', 'factory')).map((e) => e.skill.name);
		expect(names).toEqual(['test-first', 'test-helper']);
	});
});

describe('moveActive', () => {
	it.each<[number, string, number, number]>([
		[0, 'ArrowDown', 3, 1],
		[2, 'ArrowDown', 3, 0],
		[-1, 'ArrowDown', 3, 0],
		[1, 'ArrowUp', 3, 0],
		[0, 'ArrowUp', 3, 2],
		[-1, 'ArrowUp', 3, 2],
		[1, 'Home', 3, 0],
		[0, 'End', 3, 2],
		[1, 'a', 3, 1],
		[0, 'ArrowDown', 0, -1]
	])('from %i with %s over %i goes to %i', (current, key, count, next) => {
		expect(moveActive(current, key, count)).toBe(next);
	});
});

describe('clampActive', () => {
	it.each<[number, number, number]>([
		[-1, 3, 0],
		[5, 3, 2],
		[1, 3, 1],
		[0, 0, -1]
	])('%i of %i gives %i', (current, count, next) => {
		expect(clampActive(current, count)).toBe(next);
	});
});

describe('choose', () => {
	const project = skill('a', 'project');
	const personal = skill('b', 'personal');

	it.each([
		['an enabled entry adds', { skill: project, disabled: false }, 'factory', 'add'],
		['a disabled entry in the factory shares and adds', { skill: personal, disabled: true }, 'factory', 'share-and-add'],
		['a disabled entry elsewhere does nothing', { skill: personal, disabled: true }, 'workbench', 'none'],
		['no entry does nothing', undefined, 'factory', 'none']
	])('%s', (_, entry, use, kind) => {
		expect(choose(entry, use as 'factory' | 'workbench').kind).toBe(kind);
	});
});

describe('optionId', () => {
	it('prefixes the id', () => {
		expect(optionId('x')).toBe('skill-option-x');
	});
});
