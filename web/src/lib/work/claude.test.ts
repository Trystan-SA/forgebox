import { describe, expect, it } from 'vitest';
import { canConnect, claudeNotice, connectionText, usesClaude } from './claude';

const factory = (kind: string, harness: string | null) => ({ lines: [{ kind, harness }] }) as never;

describe('usesClaude', () => {
	it.each([
		['an agent line on Claude Code', [factory('agent', 'claude_code')], true],
		['another harness', [factory('agent', 'codex')], false],
		['a script', [factory('script', null)], false],
		['no factory', [], false]
	])('with %s', (_, factories, uses) => {
		expect(usesClaude(factories)).toBe(uses);
	});
});

describe('claudeNotice', () => {
	it.each([
		['not signed in', true, { signedIn: false, error: null }, 'connect'],
		['signed in', true, { signedIn: true, error: null }, null],
		['not read yet', true, { signedIn: null, error: null }, null],
		['not read', true, { signedIn: null, error: 'x' }, 'not-checked'],
		['no line needs it', false, { signedIn: false, error: 'x' }, null]
	])('says what to do when %s', (_, needed, state, notice) => {
		expect(claudeNotice(needed, state)).toBe(notice);
	});
});

describe('canConnect', () => {
	const form = { pasting: false, value: 'code', url: 'https://claude.ai', busy: false };

	it.each([
		['a code and an address', form, true],
		['only spaces', { ...form, value: '  ' }, false],
		['no address yet', { ...form, url: '' }, false],
		['a pasted token needs no address', { ...form, pasting: true, url: '' }, true],
		['while busy', { ...form, busy: true }, false]
	])('%s', (_, value, expected) => {
		expect(canConnect(value)).toBe(expected);
	});
});

describe('connectionText', () => {
	it.each([
		[{ signedIn: true, error: null }, 'Connected'],
		[{ signedIn: false, error: null }, 'Not connected'],
		[{ signedIn: null, error: null }, 'Loading'],
		[{ signedIn: true, error: 'Not read: down' }, 'Not read: down']
	])('%o reads %s', (state, expected) => {
		expect(connectionText(state)).toBe(expected);
	});
});
