import { describe, it, expect } from 'vitest';
import { ApiError } from '#lib/api/error';
import type { WorkbenchKind, WorkbenchTerminal } from '#lib/api/types';
import {
	TERMINALS_POLL_MS,
	activityLabel,
	chosenTerminal,
	defaultKind,
	kindLabel,
	needsDefault,
	sessionChanged,
	signInNotice,
	terminalNames,
	terminalsPollDelay
} from './terminals';

function terminal(id: string, patch: Partial<WorkbenchTerminal> = {}): WorkbenchTerminal {
	return { id, kind: 'shell', activity: 'waiting', command: '', ...patch };
}

function kinds(...pairs: [WorkbenchKind['kind'], boolean][]): WorkbenchKind[] {
	return pairs.map(([kind, connected]) => ({ kind, connected }));
}

describe('kindLabel', () => {
	it.each([
		['shell', 'Shell'],
		['copilot', 'Copilot'],
		['claude', 'Claude']
	] as const)('%s is %s', (kind, label) => {
		expect(kindLabel(kind)).toBe(label);
	});
});

describe('activityLabel', () => {
	it.each([
		['working', 'Working'],
		['waiting', 'Waiting for you']
	] as const)('%s is %s', (activity, label) => {
		expect(activityLabel(activity)).toBe(label);
	});
});

describe('chosenTerminal', () => {
	const list = [terminal('a'), terminal('b')];

	it.each([
		['b', 'b'],
		['gone', 'a'],
		[null, 'a']
	])('wanted %s is %s', (wanted, expected) => {
		expect(chosenTerminal(list, wanted)?.id).toBe(expected);
	});

	it('is nothing without a terminal', () => {
		expect(chosenTerminal([], 'a')).toBeNull();
	});
});

describe('defaultKind', () => {
	it.each([
		[kinds(['shell', true], ['copilot', true], ['claude', false]), 'copilot'],
		[kinds(['shell', true], ['claude', false]), 'claude'],
		[kinds(['shell', true]), 'shell'],
		[[], 'shell']
	])('%j opens %s', (offered, expected) => {
		expect(defaultKind(offered)).toBe(expected);
	});
});

describe('signInNotice', () => {
	const offered = kinds(['shell', true], ['copilot', false], ['claude', false]);

	it.each([
		['claude', 'Sign in with your Claude subscription: type /login in this terminal.'],
		['copilot', 'Connect GitHub in Settings, under GitHub.'],
		['shell', null]
	] as const)('%s says %s when it is not connected', (kind, expected) => {
		expect(signInNotice(offered, kind)).toBe(expected);
	});

	it('says nothing once the kind is connected or unknown', () => {
		expect(signInNotice(kinds(['claude', true]), 'claude')).toBeNull();
		expect(signInNotice([], 'claude')).toBeNull();
	});
});

describe('needsDefault', () => {
	it.each([
		[[], true],
		[[terminal('a')], false]
	])('%j is %s', (list, expected) => {
		expect(needsDefault(list)).toBe(expected);
	});
});

describe('terminalsPollDelay', () => {
	it('polls only while the session is ready', () => {
		expect(terminalsPollDelay(true)).toBe(TERMINALS_POLL_MS);
		expect(terminalsPollDelay(false)).toBeNull();
	});
});

describe('terminalNames', () => {
	it('numbers the kinds that repeat, in order', () => {
		const list = [
			terminal('a', { kind: 'copilot' }),
			terminal('b'),
			terminal('c', { kind: 'copilot' }),
			terminal('d', { kind: 'copilot' })
		];
		expect(terminalNames(list)).toEqual({
			a: { label: 'Copilot', rank: '1', full: 'Copilot 1' },
			b: { label: 'Shell', rank: '', full: 'Shell' },
			c: { label: 'Copilot', rank: '2', full: 'Copilot 2' },
			d: { label: 'Copilot', rank: '3', full: 'Copilot 3' }
		});
	});

	it('names a terminal after the command that opened it, and numbers the runs of one command', () => {
		const list = [
			terminal('a', { command: 'npm run dev' }),
			terminal('b'),
			terminal('c', { kind: 'claude', command: 'Start the API' }),
			terminal('d', { command: 'npm run dev' })
		];
		expect(terminalNames(list)).toEqual({
			a: { label: 'npm run dev', rank: '1', full: 'npm run dev 1' },
			b: { label: 'Shell', rank: '', full: 'Shell' },
			c: { label: 'Start the API', rank: '', full: 'Start the API' },
			d: { label: 'npm run dev', rank: '2', full: 'npm run dev 2' }
		});
	});

	it('is empty without a terminal', () => {
		expect(terminalNames([])).toEqual({});
	});
});

describe('sessionChanged', () => {
	const request = 'GET /api/v1/units/u1/session/terminals';
	it.each([
		['the session is no longer ready', new ApiError(request, 409, 'the session is not ready'), true],
		['a conflict without a message', new ApiError(request, 409, null), true],
		['a missing session', new ApiError(request, 404, 'no session'), false],
		['a server error', new ApiError(request, 500, 'failed to get the session'), false],
		['a network failure', new TypeError('Failed to fetch'), false],
		['nothing thrown', undefined, false]
	])('%s', (_, err, expected) => {
		expect(sessionChanged(err)).toBe(expected);
	});
});
