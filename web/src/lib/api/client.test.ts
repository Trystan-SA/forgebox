import { afterEach, describe, expect, it, vi } from 'vitest';
import {
	ApiError,
	getAutomationYaml,
	getWorkbenchSession,
	listProviders,
	startWorkbenchSession,
	stopWorkbenchSession
} from './client';

function reply(status: number, body?: unknown) {
	const text = body === undefined ? '' : typeof body === 'string' ? body : JSON.stringify(body);
	return vi.fn().mockResolvedValue({
		ok: status >= 200 && status < 300,
		status,
		json: async () => JSON.parse(text),
		text: async () => text
	});
}

afterEach(() => vi.unstubAllGlobals());

describe('workbench session client', () => {
	it('starts a session with the default agent', async () => {
		const fetch = reply(201, { id: 's1' });
		vi.stubGlobal('fetch', fetch);
		await expect(startWorkbenchSession('u1')).resolves.toEqual({ id: 's1' });
		const [path, init] = fetch.mock.calls[0];
		expect(path).toBe('/api/v1/units/u1/session');
		expect(init.method).toBe('POST');
		expect(JSON.parse(init.body)).toEqual({ agent: 'copilot' });
	});

	it('reads the session', async () => {
		const fetch = reply(200, { id: 's1' });
		vi.stubGlobal('fetch', fetch);
		await expect(getWorkbenchSession('u1')).resolves.toEqual({ id: 's1' });
		expect(fetch.mock.calls[0][0]).toBe('/api/v1/units/u1/session');
	});

	it('answers null when the unit has no session', async () => {
		vi.stubGlobal('fetch', reply(404, { error: 'not found' }));
		await expect(getWorkbenchSession('u1')).resolves.toBeNull();
	});

	it.each([[500], [409]])('keeps the error for %s on read', async (status) => {
		vi.stubGlobal('fetch', reply(status, { error: 'boom' }));
		await expect(getWorkbenchSession('u1')).rejects.toMatchObject({ message: 'boom', status });
	});

	it('stops with DELETE', async () => {
		const fetch = reply(200, { id: 's1', state: 'stopped' });
		vi.stubGlobal('fetch', fetch);
		await stopWorkbenchSession('u1');
		expect(fetch.mock.calls[0][1].method).toBe('DELETE');
	});

	it('raises ApiError with the status', async () => {
		vi.stubGlobal('fetch', reply(409, { error: 'no connection' }));
		const err = await startWorkbenchSession('u1').catch((e) => e);
		expect(err).toBeInstanceOf(ApiError);
		expect(err.status).toBe(409);
	});
});

describe('request failures', () => {
	it.each([
		['a JSON error body', 409, { error: 'provider in use' }, 'provider in use'],
		['an HTML error page', 502, '<html>Bad Gateway</html>', null],
		['an empty body', 500, undefined, null],
		['a JSON body without error', 400, { detail: 'x' }, null]
	])('keeps the server message from %s', async (_name, status, body, expected) => {
		vi.stubGlobal('fetch', reply(status, body));
		const err = await listProviders().catch((e) => e);
		expect(err).toBeInstanceOf(ApiError);
		expect(err).toMatchObject({ status, serverMessage: expected, request: 'GET /providers' });
	});

	it('names the method of the failed request', async () => {
		vi.stubGlobal('fetch', reply(500, { error: 'boom' }));
		const err = await stopWorkbenchSession('u1').catch((e) => e);
		expect(err.request).toBe('DELETE /units/u1/session');
	});

	it('raises ApiError when the YAML export fails', async () => {
		vi.stubGlobal('fetch', reply(404, { error: 'automation not found' }));
		const err = await getAutomationYaml('a1').catch((e) => e);
		expect(err).toBeInstanceOf(ApiError);
		expect(err).toMatchObject({
			status: 404,
			serverMessage: 'automation not found',
			request: 'GET /automations/a1/yaml'
		});
	});

	it('lets a network failure through for the caller to describe', async () => {
		vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Failed to fetch')));
		await expect(listProviders()).rejects.toBeInstanceOf(TypeError);
	});
});
