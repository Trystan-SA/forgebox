import type { UnitSkill } from '#lib/api/types';

export function disabledIds(skills: UnitSkill[]): string[] {
	return skills.filter((s) => !s.enabled).map((s) => s.id);
}

export function toggled(skills: UnitSkill[], id: string): UnitSkill[] {
	return skills.map((s) => (s.id === id ? { ...s, enabled: !s.enabled } : s));
}

export function loadedLabel(skills: UnitSkill[]): string {
	const on = skills.filter((s) => s.enabled).length;
	return `Skills ${on} of ${skills.length}`;
}

export function restartNotice(names: string[]): string | null {
	if (names.length === 0) return null;
	if (names.length === 1) return `${names[0]} changed. Restart the worker to apply.`;
	return `${names.length} skills changed. Restart the worker to apply.`;
}

export function changedNames(before: UnitSkill[], after: UnitSkill[]): string[] {
	return after
		.filter((s) => before.find((b) => b.id === s.id)?.enabled !== s.enabled)
		.map((s) => s.name);
}
