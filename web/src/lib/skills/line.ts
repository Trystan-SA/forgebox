import type { LineSkill, Skill } from '#lib/api/types';

export function ids(skills: LineSkill[]): string[] {
	return skills.map((s) => s.id);
}

export function withSkill(current: string[], id: string): string[] {
	return current.includes(id) ? current : [...current, id];
}

export function withoutSkill(current: string[], id: string): string[] {
	return current.filter((x) => x !== id);
}

export function lineSkillsOf(order: string[], skills: Skill[]): LineSkill[] {
	return order.flatMap((id) => {
		const skill = skills.find((s) => s.id === id);
		return skill ? [{ id: skill.id, name: skill.name, description: skill.description }] : [];
	});
}

export function knowing(known: Skill[], skill: Skill): Skill[] {
	return known.some((s) => s.id === skill.id) ? known : [...known, skill];
}

export function count(skills: { id: string }[]): string | null {
	if (skills.length === 0) return null;
	return skills.length === 1 ? '1 skill' : `${skills.length} skills`;
}
