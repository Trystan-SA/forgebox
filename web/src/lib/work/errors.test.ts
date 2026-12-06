import { describe, it, expect } from 'vitest';
import { ApiError } from '#lib/api/error';
import { describeError, errorTitle, extendStreak, failureMessage, NO_STREAK } from './errors';

describe('errorTitle', () => {
	it.each([
		[404, 'Page not found'],
		[403, 'Not allowed'],
		[500, 'Something went wrong'],
		[502, 'Something went wrong'],
		[0, 'Something went wrong']
	])('%i -> %s', (status, expected) => {
		expect(errorTitle(status)).toBe(expected);
	});
});

describe('describeError', () => {
	it.each([
		['an API error with a server message', new ApiError('DELETE /providers/p1', 409, 'provider in use'), 'provider in use'],
		['an API error 400 without message', new ApiError('POST /tasks', 400, null), 'request refused'],
		['an API error 401 without message', new ApiError('GET /tasks', 401, null), 'not signed in'],
		['an API error 403 without message', new ApiError('GET /audit', 403, null), 'not allowed'],
		['an API error 404 without message', new ApiError('GET /tasks/t1', 404, null), 'not found'],
		['an API error 408 without message', new ApiError('GET /tasks', 408, null), 'the server took too long'],
		['an API error 413 without message', new ApiError('POST /tasks', 413, null), 'too large'],
		['an API error 429 without message', new ApiError('POST /tasks', 429, null), 'too many requests'],
		['an API error 502 without message', new ApiError('GET /providers', 502, null), 'server error (502)'],
		['an API error 504 without message', new ApiError('GET /providers', 504, null), 'the server took too long'],
		['an API error 418 without message', new ApiError('GET /tea', 418, null), 'request refused (418)'],
		['a Chrome network failure', new TypeError('Failed to fetch'), 'cannot reach the server'],
		['a Firefox network failure', new TypeError('NetworkError when attempting to fetch resource.'), 'cannot reach the server'],
		['a Safari network failure', new TypeError('Load failed'), 'cannot reach the server'],
		['a Node network failure', new TypeError('fetch failed'), 'cannot reach the server'],
		['another TypeError', new TypeError("Cannot read properties of undefined (reading 'id')"), "Cannot read properties of undefined (reading 'id')"],
		['an Error', new Error('quota exceeded'), 'quota exceeded'],
		['an Error with no message', new Error(''), 'unknown error'],
		['a string', 'socket closed', 'socket closed'],
		['a blank string', '  ', 'unknown error'],
		['an object with a message', { message: 'boom' }, 'boom'],
		['an object without a message', { code: 42 }, '{"code":42}'],
		['an empty object', {}, 'unknown error'],
		['a number', 42, '42'],
		['null', null, 'unknown error'],
		['undefined', undefined, 'unknown error']
	])('%s', (_name, err, expected) => {
		expect(describeError(err)).toBe(expected);
	});

	it('cuts a long unknown object', () => {
		const reason = describeError({ blob: 'x'.repeat(500) });
		expect(reason.length).toBeLessThanOrEqual(201);
		expect(reason.endsWith('…')).toBe(true);
	});
});

describe('failureMessage', () => {
	it.each([
		['Task not cancelled', new ApiError('DELETE /tasks/t1', 409, 'task already finished'), 'Task not cancelled: task already finished'],
		['Providers not loaded', new TypeError('Failed to fetch'), 'Providers not loaded: cannot reach the server'],
		['Not copied', new Error('Write permission denied.'), 'Not copied: Write permission denied.'],
		['Workflow not loaded', new ApiError('GET /automations/a1', 500, null), 'Workflow not loaded: server error (500)']
	])('%s', (what, err, expected) => {
		expect(failureMessage(what, err)).toBe(expected);
	});
});

describe('extendStreak', () => {
	it.each([
		[0, true, 1],
		[1, false, 2],
		[7, false, 8]
	])('after %i failures, toast=%s', (failures, toast, next) => {
		expect(extendStreak({ failures })).toEqual({ streak: { failures: next }, toast });
	});

	it('toasts once per streak, and again after a success', () => {
		let streak = NO_STREAK;
		const toasts: boolean[] = [];
		for (const outcome of ['fail', 'fail', 'fail', 'ok', 'fail', 'fail']) {
			if (outcome === 'ok') {
				streak = NO_STREAK;
				continue;
			}
			const next = extendStreak(streak);
			streak = next.streak;
			toasts.push(next.toast);
		}
		expect(toasts).toEqual([true, false, false, true, false]);
	});
});
