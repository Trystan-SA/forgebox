import { describeError } from '#lib/work/errors';

export type DecodedGraph =
	| { ok: true; nodes: unknown[]; edges: unknown[] }
	| { ok: false; reason: string };

type DecodedList = { ok: true; list: unknown[] } | { ok: false; reason: string };

function decodeList(field: string, raw: string): DecodedList {
	if (raw.trim() === '') return { ok: true, list: [] };
	let parsed: unknown;
	try {
		parsed = JSON.parse(raw);
	} catch (err) {
		return { ok: false, reason: `${field}: ${describeError(err)}` };
	}
	if (!Array.isArray(parsed)) return { ok: false, reason: `${field}: not a list` };
	return { ok: true, list: parsed };
}

export function decodeGraph(nodes: string, edges: string): DecodedGraph {
	const decodedNodes = decodeList('nodes', nodes);
	if (!decodedNodes.ok) return decodedNodes;
	const decodedEdges = decodeList('edges', edges);
	if (!decodedEdges.ok) return decodedEdges;
	return { ok: true, nodes: decodedNodes.list, edges: decodedEdges.list };
}
