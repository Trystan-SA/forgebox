import { describe, it, expect } from 'vitest';
import type { WorkbenchSession, WorkbenchSessionState } from '#lib/api/types';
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
	showTerminal,
	stepStatuses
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
		preview_url: '',
		created_by: 'someone',
		created_at: '2026-12-06T00:00:00Z',
		updated_at: '2026-12-06T00:00:00Z',
		ended_at: null,
		...patch
	};
}

describe('stepStatuses', () => {
	it.each([
		['starting', 'boot', ['running', 'todo', 'todo', 'todo']],
		['cloning', 'clone', ['done', 'running', 'todo', 'todo']],
		['installing', 'install', ['done', 'done', 'running', 'todo']],
		['launching', 'launch', ['done', 'done', 'done', 'running']],
		['ready', '', ['done', 'done', 'done', 'done']],
		['failed', 'install', ['done', 'done', 'failed', 'todo']],
		['failed', 'boot', ['failed', 'todo', 'todo', 'todo']],
		['stopped', '', ['todo', 'todo', 'todo', 'todo']]
	] as const)('%s at step %s', (state, step, expected) => {
		const rows = stepStatuses(session({ state, step }));
		expect(rows.map((r) => r.status)).toEqual(expected);
		expect(rows.map((r) => r.step)).toEqual(['boot', 'clone', 'install', 'launch']);
	});

	it('labels the four steps', () => {
		expect(stepStatuses(null).map((r) => r.label)).toEqual(['Boot', 'Clone', 'Install', 'Launch']);
	});

	it('has nothing done without a session', () => {
		expect(stepStatuses(null).map((r) => r.status)).toEqual(['todo', 'todo', 'todo', 'todo']);
	});
});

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
