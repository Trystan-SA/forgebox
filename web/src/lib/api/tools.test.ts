import { describe, it, expect } from 'vitest';
import { decodeTools, toolInputArgs } from './tools';

describe('decodeTools', () => {
	it.each([
		['["bash","web_fetch"]', { ok: true, tools: ['bash', 'web_fetch'] }],
		['[]', { ok: true, tools: [] }],
		['', { ok: true, tools: [] }],
		['{"bash":true}', { ok: false, reason: 'not a list' }],
		['null', { ok: false, reason: 'not a list' }],
		['["bash",3]', { ok: false, reason: 'not a list of names' }]
	])('%s', (raw, expected) => {
		expect(decodeTools(raw)).toEqual(expected);
	});

	it('gives the parser reason for text that is not JSON', () => {
		const decoded = decodeTools('bash,web_fetch');
		expect(decoded.ok).toBe(false);
		expect(decoded.ok === false && decoded.reason.length > 0).toBe(true);
	});
});

describe('toolInputArgs', () => {
	it.each([
		['{"command":"ls -la"}', { command: 'ls -la' }],
		['{}', {}],
		['', {}],
		['ls -la', { input: 'ls -la' }],
		['[1,2]', { input: '[1,2]' }],
		['null', { input: 'null' }],
		['"text"', { input: '"text"' }]
	])('%s', (raw, expected) => {
		expect(toolInputArgs(raw)).toEqual(expected);
	});
});
