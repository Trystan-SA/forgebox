import type { Skill } from '#lib/api/types';
import { groupByScope, matches } from './list';

export type PickerUse = 'factory' | 'workbench';

export interface Entry {
	skill: Skill;
	disabled: boolean;
}

export type Outcome =
	| { kind: 'add'; skill: Skill }
	| { kind: 'share-and-add'; skill: Skill }
	| { kind: 'none' };

export function pickerEntries(
	skills: Skill[],
	taken: string[],
	query: string,
	use: PickerUse
): { project: Entry[]; personal: Entry[] } {
	const free = skills.filter((s) => !taken.includes(s.id) && matches(s, query));
	const groups = groupByScope(free);
	return {
		project: groups.project.map((skill) => ({ skill, disabled: false })),
		personal: groups.personal.map((skill) => ({ skill, disabled: use === 'factory' }))
	};
}

export function flatEntries(groups: { project: Entry[]; personal: Entry[] }): Entry[] {
	return [...groups.project, ...groups.personal];
}

export function moveActive(current: number, key: string, count: number): number {
	if (count <= 0) return -1;
	switch (key) {
		case 'ArrowDown':
			return current < 0 || current >= count - 1 ? 0 : current + 1;
		case 'ArrowUp':
			return current <= 0 ? count - 1 : current - 1;
		case 'Home':
			return 0;
		case 'End':
			return count - 1;
		default:
			return current;
	}
}

export function clampActive(current: number, count: number): number {
	if (count <= 0) return -1;
	return current < 0 ? 0 : Math.min(current, count - 1);
}

export function choose(entry: Entry | undefined, use: PickerUse): Outcome {
	if (!entry) return { kind: 'none' };
	if (!entry.disabled) return { kind: 'add', skill: entry.skill };
	return use === 'factory' ? { kind: 'share-and-add', skill: entry.skill } : { kind: 'none' };
}

export function optionId(skillId: string): string {
	return `skill-option-${skillId}`;
}
