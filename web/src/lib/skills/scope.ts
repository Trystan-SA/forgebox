import type { Skill, SkillScope } from '#lib/api/types';

export interface ScopeChange {
	action: 'none' | 'share' | 'unshare';
	removedFromLines: number;
	warning: string | null;
}

export function scopeChange(current: SkillScope, target: SkillScope, lines: number): ScopeChange {
	if (current === target) return { action: 'none', removedFromLines: 0, warning: null };
	if (target === 'project') return { action: 'share', removedFromLines: 0, warning: null };
	return {
		action: 'unshare',
		removedFromLines: lines,
		warning:
			lines === 0
				? null
				: lines === 1
					? 'Switching to Only me removes it from the 1 line that uses it.'
					: `Switching to Only me removes it from the ${lines} lines that use it.`
	};
}

export function deleteMessage(skill: Pick<Skill, 'name' | 'scope'>, lines: number): string {
	const where =
		lines === 0
			? ''
			: lines === 1
				? ' It is removed from the 1 line that uses it.'
				: ` It is removed from the ${lines} lines that use it.`;
	return `Delete ${skill.name}?${where} This cannot be undone.`;
}
