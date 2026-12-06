import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError, getWorkbenchSession, startWorkbenchSession, stopWorkbenchSession } from './client';

function reply(status: number, body?: unknown) {
	return vi.fn().mockResolvedValue({
		ok: status >= 200 && status < 300,
		status,
		json: async () => {
			if (body === undefined) throw new Error('no body');
			return body;
		}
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
