import { createProject, listProjects } from '#lib/api/client';
import type { Project } from '#lib/api/types';
import { pickProject } from '#lib/work/projects';

const KEY = 'forgebox_project';

type State = {
	projects: Project[];
	selectedId: string | null;
	loaded: boolean;
};

export const projectStore = $state<State>({ projects: [], selectedId: null, loaded: false });

export async function loadProjects(): Promise<void> {
	projectStore.projects = await listProjects();
	projectStore.selectedId =
		pickProject(projectStore.projects, localStorage.getItem(KEY))?.id ?? null;
	projectStore.loaded = true;
}

export function selectProject(id: string): void {
	localStorage.setItem(KEY, id);
	projectStore.selectedId = id;
}

export async function addProject(repository: string): Promise<Project> {
	const project = await createProject({ repository });
	projectStore.projects = [...projectStore.projects, project];
	selectProject(project.id);
	return project;
}
