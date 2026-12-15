import { describe, expect, it } from 'vitest';
import type { ProjectCommand, WorkbenchKind, WorkbenchSession } from '#lib/api/types';
import {
	blankDraft,
	canSave,
	commandAgents,
	commandName,
	commandTitle,
	draftOf,
	requestOf,
	runHint,
	savesOn,
	textRows
} from './commands';

function command(patch: Partial<ProjectCommand> = {}): ProjectCommand {
	return {
		id: 'c1',
		project_id: 'p1',
		name: 'npm run dev',
		kind: 'shell',
		text: 'npm run dev',
		created_by: 'ana',
		created_at: '',
		updated_at: '',
		...patch
	};
}

function session(state: WorkbenchSession['state']): WorkbenchSession {
	return { state } as WorkbenchSession;
}

describe('commandName', () => {
	it.each([
		['npm run dev', 'npm run dev'],
		['  npm run dev  ', 'npm run dev'],
		['npm install\nnpm run dev', 'npm install'],
		['echo\ta', 'echo a'],
		['', ''],
		[' \n ', ''],
		['é'.repeat(70), 'é'.repeat(60)],
		['🚀'.repeat(61), '🚀'.repeat(60)]
	])('%j is named %j', (text, name) => {
		expect(commandName(text)).toBe(name);
	});
});

describe('commandAgents', () => {
	const offered: WorkbenchKind[] = [
		{ kind: 'shell', connected: true },
		{ kind: 'claude', connected: false }
	];

	it.each([
		['the agents of a ready worker', offered, ['claude']],
		['none when a ready worker offers none', offered.slice(0, 1), []],
		['both before the worker is ready', null, ['claude', 'copilot']]
	])('is %s', (_, kinds, agents) => {
		expect(commandAgents(kinds)).toEqual(agents);
	});
});

describe('drafts', () => {
	it('starts as a shell command with nothing written', () => {
		const draft = blankDraft(['copilot']);
		expect(draft).toEqual({ form: 'shell', agent: 'copilot', shell: '', instruction: '', name: '' });
		expect(canSave(draft)).toBe(false);
	});

	it('keeps claude when no agent is offered', () => {
		expect(blankDraft([]).agent).toBe('claude');
	});

	it.each([
		['shell', ' npm run dev ', '', true],
		['shell', ' ', 'Start it', false],
		['agent', 'npm run dev', '', false],
		['agent', '', 'Start it', true]
	] as const)('%s with %j and %j can be saved: %s', (form, shell, instruction, expected) => {
		expect(canSave({ form, agent: 'claude', shell, instruction, name: '' })).toBe(expected);
	});

	it.each([
		['shell', { kind: 'shell', text: 'npm run dev', name: 'App' }],
		['agent', { kind: 'copilot', text: 'Start it', name: 'App' }]
	] as const)('%s sends only its own text', (form, expected) => {
		expect(
			requestOf({ form, agent: 'copilot', shell: 'npm run dev', instruction: 'Start it', name: 'App' })
		).toEqual(expected);
	});

	it.each([
		[
			command(),
			{ form: 'shell', agent: 'claude', shell: 'npm run dev', instruction: '', name: '' }
		],
		[
			command({ name: 'App', kind: 'copilot', text: 'Start it' }),
			{ form: 'agent', agent: 'copilot', shell: '', instruction: 'Start it', name: 'App' }
		]
	] as const)('%j is edited as %j', (saved, draft) => {
		expect(draftOf(saved, ['claude', 'copilot'])).toEqual(draft);
	});
});

describe('commandTitle', () => {
	it.each([
		[command(), 'npm run dev'],
		[command({ name: 'API', kind: 'claude', text: 'Start the API' }), 'Claude: Start the API']
	])('%j shows what will run', (saved, title) => {
		expect(commandTitle(saved)).toBe(title);
	});
});

describe('runHint', () => {
	it.each([
		[null, 'Start the worker to run this'],
		[session('failed'), 'Start the worker to run this'],
		[session('stopped'), 'Start the worker to run this'],
		[session('starting'), 'The worker is starting'],
		[session('launching'), 'The worker is starting'],
		[session('ready'), null]
	])('%j says %j', (state, hint) => {
		expect(runHint(state)).toBe(hint);
	});
});

describe('savesOn', () => {
	const key = (patch: object) => ({
		key: 'Enter',
		shiftKey: false,
		ctrlKey: false,
		metaKey: false,
		isComposing: false,
		...patch
	});

	it.each([
		['shell', key({}), true],
		['shell', key({ shiftKey: true }), false],
		['shell', key({ isComposing: true }), false],
		['shell', key({ key: 'a' }), false],
		['shell', key({ ctrlKey: true }), true],
		['agent', key({}), false],
		['agent', key({ ctrlKey: true }), true],
		['agent', key({ metaKey: true }), true],
		['agent', key({ ctrlKey: true, isComposing: true }), false]
	] as const)('%s with %j is %s', (form, event, expected) => {
		expect(savesOn(form, event)).toBe(expected);
	});
});

describe('textRows', () => {
	it.each([
		['shell', '', 1],
		['shell', 'a\nb', 2],
		['shell', 'a\n'.repeat(20), 8],
		['agent', '', 4],
		['agent', 'a\nb\nc\nd\ne', 5]
	] as const)('%s %j takes %i rows', (form, text, rows) => {
		expect(textRows(form, text)).toBe(rows);
	});
});
