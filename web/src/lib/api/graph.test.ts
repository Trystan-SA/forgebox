import { describe, it, expect } from 'vitest';
import { decodeGraph } from './graph';

describe('decodeGraph', () => {
	it.each([
		['an empty graph', '[]', '[]', { ok: true, nodes: [], edges: [] }],
		['blank fields', '', '', { ok: true, nodes: [], edges: [] }],
		[
			'a graph',
			'[{"id":"n1"}]',
			'[{"id":"e1","source":"n1","target":"n2"}]',
			{ ok: true, nodes: [{ id: 'n1' }], edges: [{ id: 'e1', source: 'n1', target: 'n2' }] }
		],
		['nodes that are not a list', '{"id":"n1"}', '[]', { ok: false, reason: 'nodes: not a list' }],
		['edges that are not a list', '[]', 'null', { ok: false, reason: 'edges: not a list' }]
	])('%s', (_name, nodes, edges, expected) => {
		expect(decodeGraph(nodes, edges)).toEqual(expected);
	});

	it('names the field that is not JSON', () => {
		const decoded = decodeGraph('[{"id":', '[]');
		expect(decoded.ok).toBe(false);
		expect(decoded.ok === false && decoded.reason.startsWith('nodes: ')).toBe(true);
	});
});
