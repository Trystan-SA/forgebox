import { describe, expect, it } from 'vitest';
import type { Factory, Skill, SkillScope } from '#lib/api/types';
import {
	filterCounts,
	filterSkills,
	groupByScope,
	placesOf,
	scopeLabel,
	usageOf,
	usedInLabel,
	type Filter
} from './list';

function skill(name: string, scope: SkillScope, description = `About ${name}`): Skill {
	return {
		id: `id-${name}`,
		project_id: 'p1',
		name,
		description,
		scope,
		owner: scope === 'personal' ? 'me' : '',
		created_by: 'me',
		created_at: '',
		updated_at: ''
	};
}

const skills = [
	skill('pr-review', 'project', 'Review a change.'),
	skill('api-conventions', 'project', 'Naming rules.'),
	skill('scratch-sql', 'personal', 'Throwaway SQL.'),
	skill('test-helper', 'personal', 'Run one test.')
];

describe('filterSkills', () => {
	it.each<[Filter, string, string[]]>([
		['all', '', ['pr-review', 'api-conventions', 'scratch-sql', 'test-helper']],
		['mine', '', ['scratch-sql', 'test-helper']],
		['project', '', ['pr-review', 'api-conventions']],
		['all', 'TEST', ['test-helper']],
		['all', 'sql', ['scratch-sql']],
		['all', 'naming', ['api-conventions']],
		['mine', 'review', []],
		['project', '  review ', ['pr-review']]
	])('%s with %j', (filter, query, names) => {
		expect(filterSkills(skills, filter, query).map((s) => s.name)).toEqual(names);
	});
});

describe('filterCounts', () => {
	it('counts each filter', () => {
		expect(filterCounts(skills)).toEqual({ all: 4, mine: 2, project: 2 });
	});
});

describe('groupByScope', () => {
	it('groups and sorts by name', () => {
		const groups = groupByScope(skills);
		expect(groups.project.map((s) => s.name)).toEqual(['api-conventions', 'pr-review']);
		expect(groups.personal.map((s) => s.name)).toEqual(['scratch-sql', 'test-helper']);
	});
});

describe('scopeLabel and usedInLabel', () => {
	it.each<[SkillScope, number, string, string]>([
		['project', 0, 'Project', 'No line'],
		['project', 1, 'Project', '1 line'],
		['project', 3, 'Project', '3 lines'],
		['personal', 0, 'Personal', 'Only you']
	])('%s with %i lines', (scope, lines, label, used) => {
		expect(scopeLabel({ scope })).toBe(label);
		expect(usedInLabel({ scope }, lines)).toBe(used);
	});
});

describe('usageOf', () => {
	const factories: Factory[] = [
		{
			id: 'f1',
			project_id: 'p1',
			name: 'Web shop',
			created_by: '',
			created_at: '',
			updated_at: '',
			entries: null,
			exits: null,
			lines: [
				{ automation_id: 'a1', name: 'Review', kind: 'workflow' as const, body: '', harness: null, model: '', router: null, at: null, next: [], skills: [{ id: 'id-pr-review', name: 'pr-review', description: '' }] },
				{ automation_id: 'a2', name: 'Develop', kind: 'workflow' as const, body: '', harness: null, model: '', router: null, at: null, next: [], skills: null }
			]
		},
		{ id: 'f2', project_id: 'p1', name: 'Empty', created_by: '', created_at: '', updated_at: '', entries: null, exits: null, lines: null }
	];

	it('lists the lines that carry the skill', () => {
		expect(usageOf('id-pr-review', factories)).toEqual([
			{ factoryId: 'f1', factoryName: 'Web shop', automationId: 'a1', lineName: 'Review' }
		]);
	});

	it('is empty for a skill on no line', () => {
		expect(usageOf('other', factories)).toEqual([]);
	});
});

describe('placesOf', () => {
	const factories: Factory[] = [
		{
			id: 'f1',
			project_id: 'p1',
			name: 'Web shop',
			created_by: '',
			created_at: '',
			updated_at: '',
			entries: null,
			exits: null,
			lines: [{ automation_id: 'a1', name: 'Review', kind: 'workflow' as const, body: '', harness: null, model: '', router: null, at: null, next: [], skills: null }]
		}
	];

	it.each([
		[{ factory_id: 'f1', automation_id: 'a1' }, { factoryName: 'Web shop', lineName: 'Review', href: '/factory?factory=f1' }],
		[{ factory_id: 'f1', automation_id: 'zz' }, { factoryName: 'Web shop', lineName: 'Line', href: '/factory?factory=f1' }],
		[{ factory_id: 'f9', automation_id: 'a1' }, { factoryName: 'Factory', lineName: 'Line', href: '/factory?factory=f9' }]
	])('names %j', (line, place) => {
		expect(placesOf([line], factories)).toEqual([place]);
	});
});
