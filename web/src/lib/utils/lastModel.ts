export interface LastModel {
	provider: string;
	model: string;
}

export const LAST_MODEL_KEY = 'forgebox.chat.lastModel';

export function readLastModel(raw: string | null): LastModel | null {
	if (raw === null) return null;
	let parsed: unknown;
	try {
		parsed = JSON.parse(raw);
	} catch {
		return null;
	}
	if (typeof parsed !== 'object' || parsed === null) return null;
	const { provider, model } = parsed as { provider?: unknown; model?: unknown };
	if (typeof provider !== 'string' || typeof model !== 'string') return null;
	return { provider, model };
}
