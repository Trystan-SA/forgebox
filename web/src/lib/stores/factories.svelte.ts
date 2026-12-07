import { createFactory, listFactories } from '#lib/api/client';
import type { Factory } from '#lib/api/types';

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
