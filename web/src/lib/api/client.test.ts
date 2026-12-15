import { afterEach, describe, expect, it, vi } from 'vitest';
import {
	addCommand,
	ApiError,
	listCommands,
	removeCommand,
	reviseCommand,
	runWorkbenchCommand,
	createSkill,
	deleteSkill,
	getWorkbenchSession,
	listSkills,
	listUnitSkills,
	deleteFactory,
	reviseFactory,
	setLineSkills,
	setUnitDisabledSkills,
	shareSkill,
	unshareSkill,
	updateSkill,
	verifySetupPassword,
	listProviders,
	attachmentUrl,
	listAttachments,
	listJournal,
	receiveRequest,
	searchRequests,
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

describe('commands client', () => {
	const body = { name: '', kind: 'shell', text: 'npm run dev' } as const;

	it.each<[string, () => Promise<unknown>, string, string | undefined, unknown]>([
		['lists', () => listCommands('p1'), '/api/v1/projects/p1/commands', undefined, undefined],
		['adds', () => addCommand('p1', body), '/api/v1/projects/p1/commands', 'POST', body],
		['revises', () => reviseCommand('p1', 'c1', body), '/api/v1/projects/p1/commands/c1', 'PUT', body],
		['removes', () => removeCommand('p1', 'c1'), '/api/v1/projects/p1/commands/c1', 'DELETE', undefined],
		['runs', () => runWorkbenchCommand('u1', 'c1'), '/api/v1/units/u1/session/commands/c1/run', 'POST', undefined]
	])('%s', async (_name, call, path, method, sent) => {
		const fetch = reply(200, {});
		vi.stubGlobal('fetch', fetch);
		await call();
		const [url, init] = fetch.mock.calls[0];
		expect(url).toBe(path);
		expect(init?.method).toBe(method);
		expect(init?.body === undefined ? undefined : JSON.parse(init.body)).toEqual(sent);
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
		['revises a factory', () => reviseFactory('f1', { name: 'F', entries: [{ kind: 'manual', name: 'Team', line_id: '' }], exits: [{ kind: 'merge', name: 'Merge', line_ids: [] }], lines: ['a1'] }), '/api/v1/factories/f1', 'PUT', { name: 'F', entries: [{ kind: 'manual', name: 'Team', line_id: '' }], exits: [{ kind: 'merge', name: 'Merge', line_ids: [] }], lines: ['a1'] }],
		['deletes a factory', () => deleteFactory('f1'), '/api/v1/factories/f1', 'DELETE', undefined],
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

describe('unit attachments client', () => {
	it('lists the images of a unit', async () => {
		const fetch = reply(200, [{ id: 'a1', name: 'a.png' }]);
		vi.stubGlobal('fetch', fetch);
		await expect(listAttachments('u1')).resolves.toEqual([{ id: 'a1', name: 'a.png' }]);
		expect(fetch.mock.calls[0][0]).toBe('/api/v1/units/u1/attachments');
	});

	it('reads an image as an object URL', async () => {
		const blob = new Blob([new Uint8Array([1, 2])], { type: 'image/png' });
		const fetch = vi.fn().mockResolvedValue({ ok: true, status: 200, blob: async () => blob });
		vi.stubGlobal('fetch', fetch);
		const create = vi.fn().mockReturnValue('blob:x');
		vi.stubGlobal('URL', { createObjectURL: create });
		await expect(attachmentUrl('u1', 'a1')).resolves.toBe('blob:x');
		expect(fetch.mock.calls[0][0]).toBe('/api/v1/units/u1/attachments/a1');
		expect(create).toHaveBeenCalledWith(blob);
	});

	it('carries the reason of a refusal', async () => {
		vi.stubGlobal('fetch', reply(404, { error: 'attachment not found' }));
		await expect(attachmentUrl('u1', 'x')).rejects.toMatchObject({ status: 404, serverMessage: 'attachment not found' });
	});
});

describe('unit journal client', () => {
	it('reads the journal of a unit', async () => {
		const fetch = reply(200, [{ id: 'r1', kind: 'received' }]);
		vi.stubGlobal('fetch', fetch);
		await expect(listJournal('u1')).resolves.toEqual([{ id: 'r1', kind: 'received' }]);
		expect(fetch.mock.calls[0][0]).toBe('/api/v1/units/u1/journal');
	});

	it('reads a null journal as empty', async () => {
		vi.stubGlobal('fetch', reply(200, 'null'));
		await expect(listJournal('u1')).resolves.toEqual([]);
	});

	it('sends the request text to the entry', async () => {
		const fetch = reply(201, { id: 'u2' });
		vi.stubGlobal('fetch', fetch);
		await expect(receiveRequest('f1', 'e1', { text: 'Fix the cart' })).resolves.toEqual({ id: 'u2' });
		const [path, init] = fetch.mock.calls[0];
		expect(path).toBe('/api/v1/factories/f1/entries/e1/requests');
		expect(init.method).toBe('POST');
		expect(JSON.parse(init.body)).toEqual({ text: 'Fix the cart' });
	});

	it('sends the fields of a form to the entry', async () => {
		const fetch = reply(201, { id: 'u3' });
		vi.stubGlobal('fetch', fetch);
		const shot = { name: 'a.png', type: 'image/png', data: 'AA==' };
		await receiveRequest('f1', 'e1', { fields: { title: 'Cart', shot } });
		expect(JSON.parse(fetch.mock.calls[0][1].body)).toEqual({ fields: { title: 'Cart', shot } });
	});

	it('carries the reason of a refusal', async () => {
		vi.stubGlobal('fetch', reply(409, { error: 'factory has no line' }));
		await expect(receiveRequest('f1', 'e1', { text: 'x' })).rejects.toMatchObject({
			status: 409,
			message: 'factory has no line'
		});
	});
});

describe('setup password client', () => {
	it('posts the setup password alone to the verify route', async () => {
		const fetch = reply(200, { verified: true });
		vi.stubGlobal('fetch', fetch);
		await expect(verifySetupPassword('s3cret')).resolves.toBeUndefined();
		const [path, init] = fetch.mock.calls[0];
		expect(path).toBe('/api/v1/setup/verify');
		expect(init.method).toBe('POST');
		expect(JSON.parse(init.body)).toEqual({ setup_password: 's3cret' });
	});

	it('rejects with the server message when the password is wrong', async () => {
		vi.stubGlobal('fetch', reply(403, { error: 'invalid setup password' }));
		await expect(verifySetupPassword('nope')).rejects.toMatchObject({
			status: 403,
			serverMessage: 'invalid setup password'
		});
	});
});

describe('searchRequests', () => {
	it('asks the units route with the query, encoded', async () => {
		const fetch = reply(200, [{ id: 'u1' }]);
		vi.stubGlobal('fetch', fetch);
		await expect(searchRequests({ project_id: 'p1', q: '100% dark', limit: '20' })).resolves.toEqual([{ id: 'u1' }]);
		expect(fetch.mock.calls[0][0]).toBe('/api/v1/units?project_id=p1&q=100%25+dark&limit=20');
	});

	it('reads a null list as empty', async () => {
		vi.stubGlobal('fetch', reply(200, 'null'));
		await expect(searchRequests({ project_id: 'p1' })).resolves.toEqual([]);
	});

	it('raises the failure of the route', async () => {
		vi.stubGlobal('fetch', reply(400, { error: 'limit must be between 1 and 100' }));
		await expect(searchRequests({ limit: '0' })).rejects.toBeInstanceOf(ApiError);
	});
});
