import type { Automation } from './types';
import type { Node, Edge } from '@xyflow/svelte';
import { updateAutomation } from './client';
import { pushToast } from '#lib/stores/toasts.svelte';
import { failureMessage } from '#lib/work/errors';

export async function saveAutomationGraph(
	id: string,
	nodes: Node[],
	edges: Edge[]
): Promise<Automation | null> {
	try {
		const updated = await updateAutomation(id, {
			nodes: JSON.stringify(nodes),
			edges: JSON.stringify(edges)
		});
		pushToast('Automation saved', 'success');
		return updated;
	} catch (err) {
		pushToast(failureMessage('Workflow not saved', err), 'error', 5000);
		return null;
	}
}

export async function saveAutomationMeta(
	id: string,
	patch: { name: string; description: string }
): Promise<Automation | null> {
	try {
		const updated = await updateAutomation(id, patch);
		pushToast('Details updated', 'success');
		return updated;
	} catch (err) {
		pushToast(failureMessage('Details not saved', err), 'error', 5000);
		return null;
	}
}