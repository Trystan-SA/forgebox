import { describe, it, expect } from 'vitest';
import type { DevicePollStatus } from '$lib/api/types';
import { SLOW_DOWN_MS, endsWait, expiryMinutes, nextInterval, pollDelay, statusMessage } from './device';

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
