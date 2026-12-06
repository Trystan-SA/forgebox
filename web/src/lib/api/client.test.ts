import { afterEach, describe, expect, it, vi } from 'vitest';
import {
	ApiError,
	getAutomationYaml,
	createSkill,
	deleteSkill,
	getWorkbenchSession,
	listSkills,
	listUnitSkills,
	setLineSkills,
	setUnitDisabledSkills,
	shareSkill,
	unshareSkill,
	updateSkill,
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

describe('skills client', () => {
	it.each<[string, () => Promise<unknown>, string, string, unknown]>([
		['lists a project', () => listSkills('p1'), '/api/v1/skills?project_id=p1', 'GET', undefined],
		['lists one scope', () => listSkills('p1', 'personal'), '/api/v1/skills?project_id=p1&scope=personal', 'GET', undefined],
		[
			'creates',
			() => createSkill({ project_id: 'p1', name: 'a', description: 'd', instructions: 'i', scope: 'personal' }),
			'/api/v1/skills',
			'POST',
			{ project_id: 'p1', name: 'a', description: 'd', instructions: 'i', scope: 'personal' }
		],
		['updates', () => updateSkill('s1', { name: 'b' }), '/api/v1/skills/s1', 'PUT', { name: 'b' }],
		['deletes', () => deleteSkill('s1'), '/api/v1/skills/s1', 'DELETE', undefined],
		['shares', () => shareSkill('s1'), '/api/v1/skills/s1/share', 'POST', undefined],
		['unshares', () => unshareSkill('s1'), '/api/v1/skills/s1/unshare', 'POST', undefined],
		['reads a worker', () => listUnitSkills('u1'), '/api/v1/units/u1/skills', 'GET', undefined],
		['switches off for a worker', () => setUnitDisabledSkills('u1', ['s1']), '/api/v1/units/u1/skills', 'PUT', { disabled: ['s1'] }],
		['sets a line', () => setLineSkills('f1', 'a1', ['s2', 's1']), '/api/v1/factories/f1/lines/a1/skills', 'PUT', { skills: ['s2', 's1'] }]
	])('%s', async (_, call, path, method, body) => {
		const fetch = reply(200, []);
		vi.stubGlobal('fetch', fetch);
		await call();
		const [url, init] = fetch.mock.calls[0];
		expect(url).toBe(path);
		expect(init.method ?? 'GET').toBe(method);
		expect(init.body === undefined ? undefined : JSON.parse(init.body)).toEqual(body);
	});

	it('reads a null list as empty', async () => {
		vi.stubGlobal('fetch', reply(200, 'null'));
		await expect(listSkills('p1')).resolves.toEqual([]);
	});

	it('carries the 409 reason', async () => {
		vi.stubGlobal('fetch', reply(409, { error: 'skill name already used' }));
		await expect(shareSkill('s1')).rejects.toMatchObject({ status: 409, serverMessage: 'skill name already used' });
	});
});
