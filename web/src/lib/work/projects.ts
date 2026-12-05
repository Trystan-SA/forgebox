import type { Project } from '$lib/api/types';

export function pickProject(projects: Project[], remembered: string | null): Project | null {
	return projects.find((p) => p.id === remembered) ?? projects[0] ?? null;
}
