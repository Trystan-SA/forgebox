import type { Factory, Skill, SkillLine } from '#lib/api/types';

export type Filter = 'all' | 'mine' | 'project';

export const FILTERS: { id: Filter; label: string }[] = [
	{ id: 'all', label: 'All' },
	{ id: 'mine', label: 'Mine' },
	{ id: 'project', label: 'Project' }
];

export function scopeLabel(skill: Pick<Skill, 'scope'>): string {
	return skill.scope === 'project' ? 'Project' : 'Personal';
}

export function matches(skill: Pick<Skill, 'name' | 'description'>, query: string): boolean {
	const needle = query.trim().toLowerCase();
	if (needle === '') return true;
	return (
		skill.name.toLowerCase().includes(needle) || skill.description.toLowerCase().includes(needle)
	);
}

function inFilter(skill: Skill, filter: Filter): boolean {
	if (filter === 'mine') return skill.scope === 'personal';
	if (filter === 'project') return skill.scope === 'project';
	return true;
}

export function filterSkills(skills: Skill[], filter: Filter, query: string): Skill[] {
	return skills.filter((s) => inFilter(s, filter) && matches(s, query));
}

export function filterCounts(skills: Skill[]): Record<Filter, number> {
	return {
		all: skills.length,
		mine: skills.filter((s) => s.scope === 'personal').length,
		project: skills.filter((s) => s.scope === 'project').length
	};
}

export interface Groups<T> {
	project: T[];
	personal: T[];
}

export function groupByScope<T extends Pick<Skill, 'name' | 'scope'>>(skills: T[]): Groups<T> {
	const byName = (a: T, b: T) => a.name.localeCompare(b.name);
	return {
		project: skills.filter((s) => s.scope === 'project').sort(byName),
		personal: skills.filter((s) => s.scope === 'personal').sort(byName)
	};
}

export interface Usage {
	factoryId: string;
	factoryName: string;
	automationId: string;
	lineName: string;
}

export function usageOf(skillId: string, factories: Factory[]): Usage[] {
	return factories.flatMap((factory) =>
		(factory.lines ?? [])
			.filter((line) => (line.skills ?? []).some((s) => s.id === skillId))
			.map((line) => ({
				factoryId: factory.id,
				factoryName: factory.name,
				automationId: line.automation_id,
				lineName: line.name
			}))
	);
}

export function usedInLabel(skill: Pick<Skill, 'scope'>, lines: number): string {
	if (skill.scope === 'personal') return 'Only you';
	if (lines === 0) return 'No line';
	return lines === 1 ? '1 line' : `${lines} lines`;
}

export interface Place {
	factoryName: string;
	lineName: string;
	href: string;
}

export function placesOf(lines: SkillLine[], factories: Factory[]): Place[] {
	return lines.map((line) => {
		const factory = factories.find((f) => f.id === line.factory_id);
		const found = factory?.lines?.find((l) => l.automation_id === line.automation_id);
		return {
			factoryName: factory?.name ?? 'Factory',
			lineName: found?.name ?? 'Line',
			href: `/factory?factory=${line.factory_id}`
		};
	});
}
