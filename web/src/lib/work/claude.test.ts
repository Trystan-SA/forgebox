import { describe, expect, it } from 'vitest';
import { claudeNotice, connectStep, onceEach, usesClaude } from './claude';

const factory = (kind: string, harness: string | null) => ({ lines: [{ kind, harness }] }) as never;

const bench = (kinds: string[], ...terminals: [string, string][]) =>
	({
		kinds: kinds.map((kind) => ({ kind })),
		terminals: terminals.map(([id, kind]) => ({ id, kind }))
	}) as never;

describe('connectStep', () => {
	const ready = { worker: true, loaded: true, status: 'ready' as const, bench: bench(['claude']) };

	it.each([
		['no worker', { ...ready, worker: false }, { do: 'create' }],
		['a session not read yet', { ...ready, loaded: false }, { do: 'wait' }],
		['a stopped session', { ...ready, status: 'idle' as const }, { do: 'start' }],
		['a failed session', { ...ready, status: 'failed' as const }, { do: 'start' }],
		['a session starting', { ...ready, status: 'starting' as const }, { do: 'wait' }],
		['terminals not read yet', { ...ready, bench: null }, { do: 'wait' }],
		['the first terminal still to come', ready, { do: 'wait' }],
		['no Claude terminal', { ...ready, bench: bench(['claude'], ['t1', 'shell']) }, { do: 'open' }],
		['a Claude terminal', { ...ready, bench: bench(['claude'], ['t1', 'shell'], ['t2', 'claude']) }, { do: 'show', terminal: 't2' }],
		['no Claude on this workbench', { ...ready, bench: bench(['shell'], ['t1', 'shell']) }, { do: 'none' }]
	])('with %s', (_, at, step) => {
		expect(connectStep(at)).toEqual(step);
	});
});

describe('onceEach', () => {
	it('lets each step through once, and again after a reset', () => {
		const once = onceEach();
		expect([once.take('open'), once.take('open'), once.take('start')]).toEqual([true, false, true]);
		once.reset();
		expect(once.take('open')).toBe(true);
	});
});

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
