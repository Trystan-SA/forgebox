import { describe, it, expect } from 'vitest';
import { ApiError, describeRequest, serverMessage } from './error';

describe('serverMessage', () => {
	it.each([
		['{"error":"provider in use"}', 'provider in use'],
		['{"error":"  spaced  "}', 'spaced'],
		['{"error":""}', null],
		['{"error":42}', null],
		['{}', null],
		['[]', null],
		['null', null],
		['<html>Bad Gateway</html>', null],
		['', null]
	])('%s -> %s', (body, expected) => {
		expect(serverMessage(body)).toBe(expected);
	});
});

describe('describeRequest', () => {
	it.each([
		['/providers', undefined, 'GET /providers'],
		['/providers/p1', 'DELETE', 'DELETE /providers/p1'],
		['/tasks', 'post', 'POST /tasks']
	])('%s %s -> %s', (path, method, expected) => {
		expect(describeRequest(path, method)).toBe(expected);
	});
});

describe('ApiError', () => {
	it('carries the request, the status and the server message', () => {
		const err = new ApiError('DELETE /providers/p1', 409, 'provider in use');
		expect(err).toBeInstanceOf(Error);
		expect(err).toMatchObject({
			name: 'ApiError',
			request: 'DELETE /providers/p1',
			status: 409,
			serverMessage: 'provider in use',
			message: 'provider in use'
		});
	});

	it('names the request and the status when the server gave no message', () => {
		const err = new ApiError('GET /providers', 502, null);
		expect(err.serverMessage).toBeNull();
		expect(err.message).toBe('GET /providers answered 502');
	});
});
