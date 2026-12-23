import { describe, it, expect } from 'vitest';
import type { WorkbenchSession, WorkbenchSessionState, UnitRun } from '#lib/api/types';
import {
	POLL_DELAY_MS,
	PREVIEW_SANDBOX,
	canStart,
	canStop,
	failure,
	isActive,
	isReady,
	pollDelay,
	showPreview,
	showLog,
	showTerminal,
	unitStatus,
	canPreview,
	hasTerminals,
	missingPreview,
	previewOf
} from './session';

function session(patch: Partial<WorkbenchSession>): WorkbenchSession {
	return {
		id: 's1',
		unit_id: 'u1',
		agent: 'copilot',
		state: 'starting',
		step: 'boot',
		reason: '',
		sandbox_id: '',
		preview_port: null,
		purpose: 'work',
		preview_url: '',
		log: '',
		created_by: 'someone',
		created_at: '2026-12-06T00:00:00Z',
		updated_at: '2026-12-06T00:00:00Z',
		ended_at: null,
		...patch
	};
}

describe('actions and visibility', () => {
	const states: WorkbenchSessionState[] = [
		'starting', 'cloning', 'installing', 'launching', 'ready', 'failed', 'stopped'
	];

	it.each([
		[null, false],
		...states.map((s) => [s, ['starting', 'cloning', 'installing', 'launching', 'ready'].includes(s)])
	] as [WorkbenchSessionState | null, boolean][])('isActive %s is %s', (state, expected) => {
		expect(isActive(state === null ? null : session({ state }))).toBe(expected);
	});

	it.each([
		[null, true, false, false],
		['starting', false, true, false],
		['cloning', false, true, false],
		['installing', false, true, false],
		['launching', false, true, false],
		['ready', false, true, true],
		['failed', true, false, false],
		['stopped', true, false, false]
	] as [WorkbenchSessionState | null, boolean, boolean, boolean][])(
		'%s: start %s, stop %s, terminal %s',
		(state, start, stop, terminal) => {
			const s = state === null ? null : session({ state });
			expect(canStart(s)).toBe(start);
			expect(canStop(s)).toBe(stop);
			expect(showTerminal(s)).toBe(terminal);
			expect(isReady(s)).toBe(terminal);
		}
	);

	it.each([
		['ready', 'http://x/p', true],
		['ready', '', false],
		['starting', 'http://x/p', false],
		['stopped', 'http://x/p', false]
	] as [WorkbenchSessionState, string, boolean][])('preview %s %s is %s', (state, url, expected) => {
		expect(showPreview(session({ state, preview_url: url }))).toBe(expected);
	});

	it('shows no preview without a session', () => {
		expect(showPreview(null)).toBe(false);
	});
});

describe('pollDelay', () => {
	it.each([
		['starting', POLL_DELAY_MS],
		['cloning', POLL_DELAY_MS],
		['installing', POLL_DELAY_MS],
		['launching', POLL_DELAY_MS],
		['ready', null],
		['failed', null],
		['stopped', null]
	] as [WorkbenchSessionState, number | null][])('%s', (state, expected) => {
		expect(pollDelay(session({ state }))).toBe(expected);
	});

	it('does not poll without a session', () => {
		expect(pollDelay(null)).toBeNull();
	});

	it('is one second', () => {
		expect(POLL_DELAY_MS).toBe(1000);
	});
});

describe('failure', () => {
	it.each([
		['failed', 'install', 'npm ci failed', { step: 'Install', reason: 'npm ci failed' }],
		['failed', 'boot', 'timeout', { step: 'Boot', reason: 'timeout' }],
		['failed', '', '', { step: '', reason: '' }],
		['stopped', '', '', null],
		['ready', '', '', null],
		['cloning', 'clone', '', null]
	] as [WorkbenchSessionState, WorkbenchSession['step'], string, ReturnType<typeof failure>][])(
		'%s %s',
		(state, step, reason, expected) => {
			expect(failure(session({ state, step, reason }))).toEqual(expected);
		}
	);

	it('is none without a session', () => {
		expect(failure(null)).toBeNull();
	});
});

describe('PREVIEW_SANDBOX', () => {
	it('lets the project run scripts and submit forms', () => {
		expect(PREVIEW_SANDBOX.split(' ')).toEqual(['allow-scripts', 'allow-forms']);
	});

	it.each(['allow-same-origin', 'allow-top-navigation', 'allow-popups'])(
		'never grants %s',
		(grant) => {
			expect(PREVIEW_SANDBOX.split(' ')).not.toContain(grant);
		}
	);
});

describe('showLog', () => {
	it.each<[WorkbenchSessionState, string | null, boolean]>([
		['starting', null, true],
		['cloning', null, true],
		['installing', null, true],
		['launching', null, true],
		['installing', 'Session not refreshed: server error (502)', false],
		['starting', 'Session not refreshed: server error (502)', false],
		['failed', null, false],
		['ready', null, false],
		['stopped', null, false]
	])('%s with refresh error %s: %s', (state, refreshError, expected) => {
		expect(showLog(session({ state }), refreshError)).toBe(expected);
	});

	it('shows no log without a session', () => {
		expect(showLog(null, null)).toBe(false);
	});
});

describe('unitStatus', () => {
	it.each([
		[null, 'idle'],
		['starting', 'starting'],
		['cloning', 'starting'],
		['installing', 'starting'],
		['launching', 'starting'],
		['ready', 'ready'],
		['failed', 'failed'],
		['stopped', 'idle']
	] as const)('%s is %s', (state, expected) => {
		expect(unitStatus(state === null ? null : session({ state }))).toBe(expected);
	});
});

describe('the preview of a request', () => {
	const runs = (...statuses: string[]) => statuses.map((status) => ({ status }) as UnitRun);

	it.each([
		['factory', ['succeeded', 'failed'], true],
		['factory', ['failed'], false],
		['workbench', ['succeeded'], false]
	] as const)('in a %s with runs %j can be started: %s', (place, statuses, expected) => {
		expect(canPreview({ place }, runs(...statuses))).toBe(expected);
	});

	it('is read from a preview session only', () => {
		expect(previewOf(session({ purpose: 'work' }))).toBeNull();
		expect(previewOf(session({ purpose: 'preview' }))?.purpose).toBe('preview');
	});

	it.each([
		['work', true],
		['preview', false]
	] as const)('a ready %s session has terminals: %s', (purpose, expected) => {
		expect(hasTerminals(session({ state: 'ready', purpose }))).toBe(expected);
	});

	it.each([
		['ready', null, true],
		['ready', 3000, false],
		['cloning', null, false]
	] as const)('a %s session with port %s says why it has no preview: %s', (state, port, said) => {
		expect(missingPreview(session({ state, preview_port: port })) !== '').toBe(said);
	});
});
