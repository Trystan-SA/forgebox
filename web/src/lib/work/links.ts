import type { Router } from '#lib/api/types';

export interface LinkLine {
	automation_id: string;
	next: string[];
	router: Router | null;
}

export type Refusal = 'unknown' | 'self' | 'twice' | 'router' | 'cycle';

const MESSAGES: Record<Refusal, string> = {
	unknown: 'That node is not in the factory.',
	self: 'A node cannot link to itself.',
	twice: 'These nodes are already linked.',
	router: 'A router leads by its routes.',
	cycle: 'That link would make a loop.'
};

export function refusalMessage(refusal: Refusal): string {
	return MESSAGES[refusal];
}

function reaches(lines: LinkLine[], start: string, goal: string): boolean {
	const seen = new Set<string>();
	const queue = [start];
	while (queue.length > 0) {
		const id = queue.pop() as string;
		if (id === goal) return true;
		if (seen.has(id)) continue;
		seen.add(id);
		queue.push(...(lines.find((l) => l.automation_id === id)?.next ?? []));
	}
	return false;
}

export function linkRefusal(lines: LinkLine[], from: string, to: string): Refusal | null {
	const source = lines.find((l) => l.automation_id === from);
	if (!source || !lines.some((l) => l.automation_id === to)) return 'unknown';
	if (from === to) return 'self';
	if (source.next.includes(to)) return 'twice';
	if (source.router) return 'router';
	if (reaches(lines, to, from)) return 'cycle';
	return null;
}

export function linkedLines<T extends LinkLine>(lines: T[], from: string, to: string): T[] | null {
	if (linkRefusal(lines, from, to) !== null) return null;
	return lines.map((l) => (l.automation_id === from ? { ...l, next: [...l.next, to] } : l));
}

export function unlinkedLines<T extends LinkLine>(lines: T[], from: string, to: string): T[] {
	return lines.map((l) => (l.automation_id === from ? { ...l, next: l.next.filter((id) => id !== to) } : l));
}

export function withoutLinksTo<T extends LinkLine>(lines: T[], id: string): T[] {
	return lines.map((l) => (l.next.includes(id) ? { ...l, next: l.next.filter((n) => n !== id) } : l));
}
