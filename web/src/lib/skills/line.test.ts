import { describe, expect, it } from 'vitest';
import type { Skill } from '#lib/api/types';
import { count, ids, knowing, lineSkillsOf, withSkill, withoutSkill } from './line';

const skill = (id: string): Skill => ({
	id,
	project_id: 'p1',
	name: `name-${id}`,
	description: `about ${id}`,
	scope: 'project',
	owner: '',
	created_by: '',
	created_at: '',
	updated_at: ''
});

describe('line skills', () => {
	it.each<[string[], string, string[]]>([
		[[], 'a', ['a']],
		[['a'], 'b', ['a', 'b']],
		[['a', 'b'], 'a', ['a', 'b']]
	])('adds to %j the id %s', (current, id, next) => {
		expect(withSkill(current, id)).toEqual(next);
	});

	it.each<[string[], string, string[]]>([
		[['a', 'b'], 'a', ['b']],
		[['a'], 'z', ['a']],
		[[], 'a', []]
	])('removes from %j the id %s', (current, id, next) => {
		expect(withoutSkill(current, id)).toEqual(next);
	});

	it('lists ids in order', () => {
		expect(ids([{ id: 'b', name: 'b', description: '' }, { id: 'a', name: 'a', description: '' }])).toEqual(['b', 'a']);
	});

	it('rebuilds the line skills in the given order and drops unknown ids', () => {
		expect(lineSkillsOf(['b', 'x', 'a'], [skill('a'), skill('b')])).toEqual([
			{ id: 'b', name: 'name-b', description: 'about b' },
			{ id: 'a', name: 'name-a', description: 'about a' }
		]);
	});
});

describe('knowing', () => {
	it.each<[string[], string, string[]]>([
		[[], 'a', ['a']],
		[['a'], 'b', ['a', 'b']],
		[['a', 'b'], 'a', ['a', 'b']]
	])('known %j and created %s give %j', (known, created, expected) => {
		expect(knowing(known.map(skill), skill(created)).map((s) => s.id)).toEqual(expected);
	});

	it('keeps the stored version of a skill already known', () => {
		const stored = { ...skill('a'), description: 'stored' };
		expect(knowing([stored], skill('a'))).toEqual([stored]);
	});
});

describe('count', () => {
	it.each<[number, string | null]>([
		[0, null],
		[1, '1 skill'],
		[2, '2 skills'],
		[12, '12 skills']
	])('labels %i as %j', (n, label) => {
		expect(count(Array.from({ length: n }, (_, i) => ({ id: `${i}` })))).toBe(label);
	});
});
