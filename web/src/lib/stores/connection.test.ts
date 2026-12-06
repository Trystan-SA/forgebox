import { describe, it, expect } from 'vitest';
import { closeProblem, connectionLabel } from './connection';

describe('connectionLabel', () => {
	it.each([
		[true, null, 'Connected'],
		[true, 'server not reachable', 'Connected'],
		[false, null, 'Disconnected'],
		[false, 'server not reachable', 'Disconnected: server not reachable']
	])('connected=%s problem=%s -> %s', (connected, problem, expected) => {
		expect(connectionLabel(connected, problem)).toBe(expected);
	});
});

describe('closeProblem', () => {
	it.each([
		[1006, '', 'server not reachable'],
		[1001, 'going away', 'server restarting'],
		[4001, 'auth failed', 'not signed in'],
		[1000, '', 'closed by the server'],
		[1011, 'internal error', 'internal error'],
		[1011, '', 'closed (1011)']
	])('%i %s -> %s', (code, reason, expected) => {
		expect(closeProblem(code, reason)).toBe(expected);
	});
});
