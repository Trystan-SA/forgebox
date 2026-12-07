import { goto } from '$app/navigation';
import { createFactory, listFactories } from '#lib/api/client';
import type { Factory } from '#lib/api/types';
import { projectStore } from '#lib/stores/projects.svelte';
import { pushToast } from '#lib/stores/toasts.svelte';
import { failureMessage } from '#lib/work/errors';

type State = {
	factories: Factory[];
	loaded: boolean;
};

export const factoryStore = $state<State>({ factories: [], loaded: false });

export async function loadFactories(projectId: string): Promise<void> {
	factoryStore.factories = await listFactories(projectId);
	factoryStore.loaded = true;
}

export async function addFactory(projectId: string, name: string): Promise<Factory> {
	const created = await createFactory({ project_id: projectId, name, lines: [] });
	factoryStore.factories = [...factoryStore.factories, created];
	return created;
}

export async function openNewFactory(name: string, addNode = false): Promise<boolean> {
	const projectId = projectStore.selectedId;
	if (!projectId) return false;
	try {
		const created = await addFactory(projectId, name);
		await goto(`/factory?factory=${created.id}&edit${addNode ? '&node' : ''}`);
		return true;
	} catch (err) {
		pushToast(failureMessage('Factory not created', err), 'error', 5000);
		return false;
	}
}
