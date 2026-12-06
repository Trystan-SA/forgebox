import { describe, expect, it } from 'vitest';
import type { UnitSkill } from '#lib/api/types';
import { changedNames, disabledIds, loadedLabel, restartNotice, toggled } from './worker';

function unitSkill(name: string, enabled: boolean): UnitSkill {
	return {
		id: `id-${name}`,
		project_id: 'p1',
		name,
		description: '',
		scope: 'project',
		owner: '',
		created_by: '',
		created_at: '',
		updated_at: '',
		enabled
	};
}

const skills = [unitSkill('a', true), unitSkill('b', false), unitSkill('c', true)];

describe('worker skills', () => {
	it('lists the disabled ids', () => {
		expect(disabledIds(skills)).toEqual(['id-b']);
	});

	it('toggles one skill', () => {
		expect(disabledIds(toggled(skills, 'id-a'))).toEqual(['id-a', 'id-b']);
		expect(disabledIds(toggled(skills, 'id-b'))).toEqual([]);
	});

	it('does not mutate', () => {
		toggled(skills, 'id-a');
		expect(skills[0].enabled).toBe(true);
	});

	it.each<[UnitSkill[], string]>([
		[skills, 'Skills 2 of 3'],
		[[], 'Skills 0 of 0']
	])('labels the loaded count', (list, label) => {
		expect(loadedLabel(list)).toBe(label);
	});

	it('names what changed since the baseline', () => {
		const after = toggled(toggled(skills, 'id-a'), 'id-b');
		expect(changedNames(skills, after)).toEqual(['a', 'b']);
		expect(changedNames(skills, toggled(toggled(skills, 'id-a'), 'id-a'))).toEqual([]);
	});

	it.each<[string[], string | null]>([
		[[], null],
		[['test-helper'], 'test-helper changed. Restart the worker to apply.'],
		[['a', 'b'], '2 skills changed. Restart the worker to apply.']
	])('restart notice for %j', (names, notice) => {
		expect(restartNotice(names)).toBe(notice);
	});
});
