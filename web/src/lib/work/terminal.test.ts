import { describe, it, expect } from 'vitest';
import {
	authFrame,
	clampSize,
	closeMessage,
	parseServerFrame,
	resizeFrame,
	terminalUrl
} from './terminal';

describe('terminalUrl', () => {
	it.each([
		['https:', 'app.example.com', 'abc', 't1', 'wss://app.example.com/api/v1/workbench/sessions/abc/terminals/t1'],
		['http:', 'localhost:3000', 'abc', 't2', 'ws://localhost:3000/api/v1/workbench/sessions/abc/terminals/t2']
	])('%s %s', (protocol, host, id, terminal, expected) => {
		expect(terminalUrl({ protocol, host }, id, terminal)).toBe(expected);
	});
});

describe('frames', () => {
	it('builds the auth frame', () => {
		expect(JSON.parse(authFrame('tok'))).toEqual({ type: 'auth', payload: { token: 'tok' } });
	});

	it.each([
		[80, 24, 80, 24],
		[0, 0, 1, 1],
		[-5, 5000, 1, 1000],
		[1000, 1001, 1000, 1000],
		[80.7, 24.2, 81, 24]
	])('clamps %s x %s to %s x %s', (cols, rows, c, r) => {
		expect(clampSize(cols, rows)).toEqual({ cols: c, rows: r });
		expect(JSON.parse(resizeFrame(cols, rows))).toEqual({
			type: 'resize',
			payload: { cols: c, rows: r }
		});
	});

	it('clamps NaN to the minimum', () => {
		expect(clampSize(NaN, NaN)).toEqual({ cols: 1, rows: 1 });
	});
});

describe('parseServerFrame', () => {
	it.each([
		['{"type":"auth_ok"}', { type: 'auth_ok' }],
		['{"type":"exit","payload":{"code":0}}', { type: 'exit', code: 0 }],
		['{"type":"exit","payload":{"code":130}}', { type: 'exit', code: 130 }],
		['{"type":"exit"}', { type: 'unreadable', reason: 'exit without a code' }],
		['{"type":"exit","payload":{"code":"x"}}', { type: 'unreadable', reason: 'exit without a code' }],
		['{"type":"other","payload":{}}', { type: 'unreadable', reason: 'unknown type "other"' }],
		['{"payload":{}}', { type: 'unreadable', reason: 'unknown type "undefined"' }],
		['null', { type: 'unreadable', reason: 'not an object' }],
		['42', { type: 'unreadable', reason: 'not an object' }]
	])('%s', (text, expected) => {
		expect(parseServerFrame(text)).toEqual(expected);
	});

	it.each([['not json'], ['']])('gives the parser reason for %j', (text) => {
		const frame = parseServerFrame(text);
		expect(frame.type).toBe('unreadable');
		expect(frame.type === 'unreadable' && frame.reason.length > 0).toBe(true);
	});
});

describe('closeMessage', () => {
	it.each([
		[4001, 'Not signed in.'],
		[4004, 'Terminal not available.'],
		[1006, 'Connection lost.'],
		[1000, 'Connection lost.']
	])('%s', (code, expected) => {
		expect(closeMessage(code)).toBe(expected);
	});
});
