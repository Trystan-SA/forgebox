import { describe, it, expect } from 'vitest';
import type { DevicePollStatus } from '#lib/api/types';
import {
	MAX_FAILURES,
	SLOW_DOWN_MS,
	afterAnswer,
	afterFailure,
	endsWait,
	expiryMinutes,
	nextInterval,
	pollDelay,
	statusMessage
} from './device';
import type { Step } from './device';

describe('nextInterval', () => {
	it.each<[DevicePollStatus, number, number]>([
		['pending', 5, 5],
		['slow_down', 5, 10],
		['slow_down', 10, 15],
		['connected', 5, 5]
	])('%s from %is -> %is', (status, interval, expected) => {
		expect(nextInterval(status, interval)).toBe(expected);
	});
});

describe('pollDelay', () => {
	it.each([
		[5, 5000],
		[10, 10000],
		[0, 1000],
		[-3, 1000]
	])('%is -> %ims', (interval, expected) => {
		expect(pollDelay(interval)).toBe(expected);
	});

	it('adds five seconds on slow_down', () => {
		expect(SLOW_DOWN_MS).toBe(5000);
		expect(pollDelay(nextInterval('slow_down', 5))).toBe(10000);
	});
});

describe('endsWait', () => {
	it.each<[DevicePollStatus, boolean]>([
		['pending', false],
		['slow_down', false],
		['expired', true],
		['denied', true],
		['connected', true]
	])('%s -> %s', (status, expected) => {
		expect(endsWait(status)).toBe(expected);
	});
});

describe('statusMessage', () => {
	it.each<[DevicePollStatus, string | null]>([
		['expired', 'The code expired. Try again.'],
		['denied', 'Access was denied. Try again.'],
		['pending', null],
		['slow_down', null],
		['connected', null]
	])('%s', (status, expected) => {
		expect(statusMessage(status)).toBe(expected);
	});
});

describe('expiryMinutes', () => {
	it.each([
		[899, 15],
		[900, 15],
		[901, 16],
		[60, 1],
		[1, 1],
		[0, 1]
	])('%i seconds -> %i minutes', (seconds, minutes) => {
		expect(expiryMinutes(seconds)).toBe(minutes);
	});
});

describe('afterAnswer', () => {
	it.each<[DevicePollStatus, Step]>([
		['pending', { kind: 'wait', wait: { interval: 5, failures: 0 } }],
		['slow_down', { kind: 'wait', wait: { interval: 10, failures: 0 } }],
		['connected', { kind: 'connected' }],
		['expired', { kind: 'stop', message: 'The code expired. Try again.' }],
		['denied', { kind: 'stop', message: 'Access was denied. Try again.' }]
	])('%s', (status, expected) => {
		expect(afterAnswer(status, { interval: 5, failures: 0 })).toEqual(expected);
	});

	it('forgets earlier failures once GitHub answers', () => {
		expect(afterAnswer('pending', { interval: 5, failures: 2 })).toEqual({
			kind: 'wait',
			wait: { interval: 5, failures: 0 }
		});
	});
});

describe('afterFailure', () => {
	it.each([
		[0, { kind: 'wait', wait: { interval: 5, failures: 1 } }],
		[1, { kind: 'wait', wait: { interval: 5, failures: 2 } }],
		[2, { kind: 'stop', message: 'GitHub is not answering: cannot reach the server. Try again.' }],
		[5, { kind: 'stop', message: 'GitHub is not answering: cannot reach the server. Try again.' }]
	])('after %i failures', (failures, expected) => {
		expect(afterFailure({ interval: 5, failures }, 'cannot reach the server')).toEqual(expected);
	});

	it('allows two failures in a row', () => {
		expect(MAX_FAILURES).toBe(3);
	});
});
