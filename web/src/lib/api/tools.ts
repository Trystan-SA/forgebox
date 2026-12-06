import { describeError } from '#lib/work/errors';

export type DecodedTools = { ok: true; tools: string[] } | { ok: false; reason: string };

export function decodeTools(raw: string): DecodedTools {
	if (raw.trim() === '') return { ok: true, tools: [] };
	let parsed: unknown;
	try {
		parsed = JSON.parse(raw);
	} catch (err) {
		return { ok: false, reason: describeError(err) };
	}
	if (!Array.isArray(parsed)) return { ok: false, reason: 'not a list' };
	if (!parsed.every((tool) => typeof tool === 'string')) {
		return { ok: false, reason: 'not a list of names' };
	}
	return { ok: true, tools: parsed };
}

export function toolInputArgs(raw: string): Record<string, unknown> {
	if (raw.trim() === '') return {};
	let parsed: unknown;
	try {
		parsed = JSON.parse(raw);
	} catch {
		return { input: raw };
	}
	if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return { input: raw };
	return parsed as Record<string, unknown>;
}
