import { describe, expect, it } from 'vitest';
import type { Automation, Factory, Unit } from '#lib/api/types';
import {
	addable,
	canSave,
	draftOf,
	entryProblem,
	factoryName,
	holdsUnits,
	isBlank,
	isDirty,
	kindLabel,
	requestOf,
	withEntry,
	withExit,
	withExitAgent,
	withExitNamed,
	withoutExit,
	withEntryForm,
	relinkable,
	removesLink,
	saveHint,
	withLinkCut,
	withRelink,
	withUnlink,
	withEntryNamed,
	withEntryTarget,
	withExitTarget,
	withLink,
	withoutNodes,
	removable,
	remapped,
	rebased,
	withLineSkills,
	withMoved,
	withCustomLine,
	withLineEdited,
	lineProblem,
	withLine,
	withLineChained,
	lineLinkRefusal,
	withLineLinked,
	withLineUnlinked,
	withoutEntry,
	withoutLine,
	withRouterMode,
	namedByPerson,
	MAX_LINE_BODY
} from './draft';

const factory: Factory = {
	id: 'f1',
	project_id: 'p1',
	name: 'Product',
	entries: [{ id: 'e1', kind: 'sentry', name: 'Sentry errors', line_id: 'a2', detached: false, form: null, at: null }],
	exits: [{ id: 'x1', kind: 'merge', name: 'Merge', line_ids: [], detached: false, harness: null, model: '', body: '', at: null }],
	lines: [
		{ automation_id: 'a1', name: 'Review', kind: 'workflow' as const, body: '', harness: null, model: '', router: null, at: null, skills: [], next: [] },
		{ automation_id: 'a2', name: 'Code', kind: 'workflow' as const, body: '', harness: null, model: '', router: null, at: null, skills: [], next: [] },
		{ automation_id: 'a3', name: 'QA', kind: 'workflow' as const, body: '', harness: null, model: '', router: null, at: null, skills: [], next: [] }
	],
	created_by: 'ana',
	created_at: '',
	updated_at: ''
};

const automation = (id: string, name: string): Automation => ({ id, name }) as Automation;

const unit = (line: string, place: Unit['place'] = 'factory', factory_id = 'f1'): Unit =>
	({ place, factory_id, line_id: line }) as Unit;

describe('draftOf', () => {
	it('copies the factory so editing never touches it', () => {
		const draft = draftOf(factory);
		draft.entries[0].name = 'changed';
		draft.lines[0].name = 'changed';
		expect(factory.entries?.[0].name).toBe('Sentry errors');
		expect(factory.lines?.[0].name).toBe('Review');
	});

	it('reads null lists as empty', () => {
		const draft = draftOf({ ...factory, entries: null, lines: null });
		expect(draft.entries).toEqual([]);
		expect(draft.lines).toEqual([]);
	});
});

describe('entries', () => {
	it('adds an entry named after its kind with a fresh id each time', () => {
		let draft = draftOf(factory);
		draft = withEntry(draft, 'linear');
		draft = withEntry(draft, 'linear', 'a3');
		expect(draft.entries.slice(1).map((e) => [e.id, e.kind, e.name, e.line_id])).toEqual([
			['new:1', 'linear', 'Linear', ''],
			['new:2', 'linear', 'Linear', 'a3']
		]);
	});

	it('takes a given name', () => {
		expect(withEntry(draftOf(factory), 'notion', '', 'Backlog').entries[1].name).toBe('Backlog');
	});

	it('renames and removes by id only', () => {
		let draft = withEntry(draftOf(factory), 'manual', '', 'Product team');
		draft = withEntryNamed(draft, 'e1', 'Errors');
		expect(draft.entries.map((e) => e.name)).toEqual(['Errors', 'Product team']);
		draft = withoutEntry(draft, 'e1');
		expect(draft.entries.map((e) => e.name)).toEqual(['Product team']);
	});

	it.each([
		['sentry', 'Sentry'],
		['github', 'GitHub'],
		['manual', 'Manual']
	] as const)('labels %s as %s', (kind, label) => {
		expect(kindLabel(kind)).toBe(label);
	});

	it.each([
		['', 'missing'],
		['   ', 'missing'],
		['a', null],
		['é'.repeat(60), null],
		['é'.repeat(61), 'too-long'],
		['  ' + 'x'.repeat(60) + '  ', null]
	])('judges the name %j as %s', (name, problem) => {
		expect(entryProblem(name)).toBe(problem);
	});
});

describe('exits', () => {
	it('adds an exit named after its kind, renames and removes it', () => {
		let draft = withExit(draftOf(factory), 'pull_request');
		draft = withExit(draft, 'message', '', 'Tell the team');
		expect(draft.exits.slice(1).map((e) => [e.id, e.kind, e.name])).toEqual([
			['new:1', 'pull_request', 'Open a pull request'],
			['new:2', 'message', 'Tell the team']
		]);
		draft = withExitNamed(draft, 'x1', 'Merge to main');
		expect(draft.exits[0].name).toBe('Merge to main');
		draft = withoutExit(draft, 'x1');
		expect(draft.exits.map((e) => e.id)).toEqual(['new:1', 'new:2']);
	});

	it('counts in dirtiness, validity and the request', () => {
		const draft = withExit(draftOf(factory), 'message', '', 'Tell the team');
		expect(isDirty(draft, factory)).toBe(true);
		expect(canSave(withExitNamed(draft, 'x1', ' '))).toBe(false);
		expect(requestOf(draft).exits).toEqual([
			{ id: 'x1', kind: 'merge', name: 'Merge', line_ids: [] },
			{ kind: 'message', name: 'Tell the team', line_ids: [], detached: true }
		]);
	});
});

describe('saveHint', () => {
	it.each([
		['a draft that can be stored', draftOf(factory), false, 'Save the changes to this factory'],
		['a save under way', draftOf(factory), true, 'Saving the factory'],
		['a factory with no name', { ...draftOf(factory), name: '  ' }, false, 'Name the factory to save'],
		[
			'a broken rule in a node',
			withExitNamed(withExit(draftOf(factory), 'message', '', 'Tell the team'), 'x1', ' '),
			false,
			'Fix the flagged node to save'
		]
	])('says what Save does for %s', (_, draft, saving, hint) => {
		expect(saveHint(draft, saving)).toBe(hint);
	});
});

describe('isBlank', () => {
	it.each([
		[{ entries: [], exits: [], lines: [] }, true],
		[{ entries: null, exits: null, lines: null }, true],
		[{ entries: [1], exits: [], lines: [] }, false],
		[{ entries: [], exits: [1], lines: [] }, false],
		[{ entries: [], exits: [], lines: [1] }, false]
	])('judges %j as %s', (shape, blank) => {
		expect(isBlank(shape)).toBe(blank);
	});
});

describe('factoryName', () => {
	it.each([
		['Product', 'Product'],
		['  Product factory  ', 'Product factory'],
		['', null],
		[' \t ', null]
	])('reads %j as %j', (raw, name) => {
		expect(factoryName(raw)).toBe(name);
	});
});

describe('entry targets', () => {
	it('retargets one entry only', () => {
		const draft = withEntry(draftOf(factory), 'manual', '', 'Team');
		const moved = withEntryTarget(draft, 'e1', 'a3');
		expect(moved.entries.map((e) => e.line_id)).toEqual(['a3', '']);
	});

	it('sends the entries of a removed line back to the first line', () => {
		const draft = withoutLine(draftOf(factory), 'a2');
		expect(draft.entries[0].line_id).toBe('');
	});
});

describe('lines', () => {
	it('adds an automation once, at the end', () => {
		let draft = withLine(draftOf(factory), automation('a4', 'Deploy'));
		draft = withLine(draft, automation('a4', 'Deploy'));
		draft = withLine(draft, automation('a1', 'Review'));
		expect(draft.lines.map((l) => l.automation_id)).toEqual(['a1', 'a2', 'a3', 'a4']);
		expect(draft.lines[3]).toEqual({ automation_id: 'a4', name: 'Deploy', kind: 'workflow' as const, body: '', harness: null, model: '', router: null, at: null, skills: [], next: [] });
	});

	it('removes a line', () => {
		expect(withoutLine(draftOf(factory), 'a2').lines.map((l) => l.automation_id)).toEqual(['a1', 'a3']);
	});

	it.each([
		['a1', 'a3', [['a2', 'a3'], [], []]],
		['a3', 'a1', [['a2'], [], ['a1']]],
		['a1', 'a2', [['a2'], [], []]],
		['a1', 'ghost', [['a2'], [], []]],
		['ghost', 'a1', [['a2'], [], []]]
	] as const)('chains %s to %s by adding a link and keeping the order', (anchor, id, next) => {
		const base = withLineLinked(draftOf(factory), 'a1', 'a2');
		const chained = withLineChained(base, anchor, id);
		expect(chained.lines.map((l) => l.automation_id)).toEqual(['a1', 'a2', 'a3']);
		expect(chained.lines.map((l) => l.next)).toEqual(next);
	});

	it('chains a line to a router through its otherwise, keeping the order', () => {
		const withRouter = withCustomLine(draftOf(factory), 'router');
		const router = withRouter.lines[withRouter.lines.length - 1].automation_id;
		const chained = withLineChained(withRouter, router, 'a1');
		expect(chained.lines.map((l) => l.automation_id)).toEqual(withRouter.lines.map((l) => l.automation_id));
		expect(chained.lines.find((l) => l.automation_id === router)?.router?.otherwise).toEqual(['a1']);
	});

	it('offers the automations that are not lines yet', () => {
		const all = [automation('a1', 'Review'), automation('a9', 'Ship')];
		expect(addable(draftOf(factory), all).map((a) => a.id)).toEqual(['a9']);
	});

	it.each([
		[[unit('a1')], 'a1', true],
		[[unit('a1')], 'a2', false],
		[[unit('a1', 'workbench')], 'a1', false],
		[[unit('a1', 'factory', 'other')], 'a1', false],
		[[], 'a1', false]
	])('knows whether a line holds units %#', (units, line, held) => {
		expect(holdsUnits(units, 'f1', line)).toBe(held);
	});
});

describe('saving', () => {
	it('is allowed for a named factory with valid entries', () => {
		expect(canSave(draftOf(factory))).toBe(true);
	});

	it.each([
		['an empty name', { name: '  ' }],
		['an unnamed entry', { entries: [{ id: 'e1', kind: 'sentry' as const, name: ' ', line_id: '', detached: false, form: null, at: null }] }]
	])('is refused with %s', (_, change) => {
		expect(canSave({ ...draftOf(factory), ...change })).toBe(false);
	});

	it('sees a change of name, entries or line order, and nothing else', () => {
		const draft = draftOf(factory);
		expect(isDirty(draft, factory)).toBe(false);
		expect(isDirty({ ...draft, name: 'Other' }, factory)).toBe(true);
		expect(isDirty(withEntry(draft, 'manual'), factory)).toBe(true);
		expect(isDirty(withEntryNamed(draft, 'e1', 'x'), factory)).toBe(true);
		expect(isDirty(withLineLinked(draft, 'a1', 'a3'), factory)).toBe(true);
		expect(isDirty(withoutLine(draft, 'a3'), factory)).toBe(true);
	});

	it('builds the request: trimmed, ids only for stored entries, lines as ids', () => {
		let draft = { ...draftOf(factory), name: ' Product ' };
		draft = withEntry(draft, 'manual', 'a1', ' Product team ');
		expect(requestOf(draft)).toEqual({
			name: 'Product',
			entries: [
				{ id: 'e1', kind: 'sentry', name: 'Sentry errors', line_id: 'a2' },
				{ kind: 'manual', name: 'Product team', line_id: 'a1' }
			],
			exits: [{ id: 'x1', kind: 'merge', name: 'Merge', line_ids: [] }],
			lines: ['a1', 'a2', 'a3']
		});
	});
});

describe('script and agent lines', () => {
	it('adds a fresh line of each kind after the others', () => {
		let draft = withCustomLine(draftOf(factory), 'script');
		draft = withCustomLine(draft, 'agent');
		const added = draft.lines.slice(-2);
		expect(added.map((l) => [l.automation_id, l.kind, l.name, l.harness])).toEqual([
			['new:1', 'script', 'Script', null],
			['new:2', 'agent', 'AI agent', 'claude_code']
		]);
	});

	it('edits one line only', () => {
		const draft = withLineEdited(withCustomLine(draftOf(factory), 'script'), 'new:1', {
			body: 'make lint'
		});
		expect(draft.lines.map((l) => l.body)).toEqual([...factory.lines!.map(() => ''), 'make lint']);
	});

	it.each([
		['script', 'Lint', '', null, null],
		['script', ' ', '', null, 'name'],
		['script', 'x'.repeat(61), '', null, 'name-long'],
		['script', 'Lint', 'x'.repeat(20001), null, 'body-long'],
		['agent', 'Triage', '', null, 'harness'],
		['agent', 'Triage', 'Sort it', 'codex', null],
		['workflow', '', '', null, null]
	] as const)('judges a %s line named "%s" as %s', (kind, name, body, harness, problem) => {
		const line = { automation_id: 'l1', name, kind, body, harness, model: '', router: null, at: null, skills: [], next: [] };
		expect(lineProblem(line)).toBe(problem);
	});

	it('blocks saving a line with a problem', () => {
		const draft = withCustomLine(draftOf(factory), 'agent');
		expect(canSave(withLineEdited(draft, 'new:1', { harness: 'codex' as const, model: 'gpt-5' }))).toBe(true);
	});

	it('sends workflows as ids and the others as objects', () => {
		let draft = withLineEdited(withCustomLine(draftOf(factory), 'agent'), 'new:1', {
			name: ' Triage ',
			body: 'Sort it',
			harness: 'codex' as const, model: 'gpt-5'
		});
		draft = withCustomLine(draft, 'script');
		const lines = requestOf(draft).lines;
		expect(lines.slice(0, factory.lines!.length)).toEqual(factory.lines!.map((l) => l.automation_id));
		expect(lines.slice(factory.lines!.length)).toEqual([
			{ id: 'new:1', kind: 'agent', name: 'Triage', body: 'Sort it', harness: 'codex', model: 'gpt-5' },
			{ id: 'new:2', kind: 'script', name: 'Script', body: '', harness: '', model: '' }
		]);
	});

	it('sees an edited script as a change', () => {
		const base = withCustomLine(draftOf(factory), 'script');
		const saved = { ...factory, lines: base.lines };
		expect(isDirty(base, saved)).toBe(false);
		expect(isDirty(withLineEdited(base, 'new:1', { body: 'x' }), saved)).toBe(true);
	});
});

describe('moving nodes', () => {
	const placed = { x: 300, y: 80 };

	it.each([
		['entry', 'e1'],
		['exit', 'x1'],
		['line', 'a1']
	] as const)('places the %s and leaves the others', (kind, id) => {
		const draft = withMoved(draftOf(factory), { kind, id }, placed);
		const all = [
			...draft.entries.map((e) => [`entry:${e.id}`, e.at] as const),
			...draft.exits.map((e) => [`exit:${e.id}`, e.at] as const),
			...draft.lines.map((l) => [`line:${l.automation_id}`, l.at] as const)
		];
		expect(all.filter(([, at]) => at !== null)).toEqual([[`${kind}:${id}`, placed]]);
	});

	it('counts a move as a change and sends it', () => {
		const draft = withMoved(draftOf(factory), { kind: 'line', id: 'a1' }, placed);
		expect(isDirty(draft, factory)).toBe(true);
		const lines = requestOf(draft).lines;
		expect(lines[0]).toEqual({ id: 'a1', kind: 'workflow', name: 'Review', body: '', harness: '', model: '', x: 300, y: 80 });
		expect(lines[1]).toBe('a2');
	});

	it('sends the place of entries and exits', () => {
		let draft = withMoved(draftOf(factory), { kind: 'entry', id: 'e1' }, placed);
		draft = withMoved(draft, { kind: 'exit', id: 'x1' }, { x: 1, y: 2 });
		const request = requestOf(draft);
		expect(request.entries[0]).toMatchObject({ x: 300, y: 80 });
		expect(request.exits[0]).toMatchObject({ x: 1, y: 2 });
	});
});

describe('exit sources', () => {
	it('creates an exit fed by a line', () => {
		const draft = withExit(draftOf(factory), 'merge', 'a2');
		expect(draft.exits.at(-1)?.line_ids).toEqual(['a2']);
	});

	it('refeeds one exit only', () => {
		const draft = withExitTarget(draftOf(factory), 'x1', 'a2');
		expect(draft.exits.map((e) => e.line_ids)).toEqual([['a2']]);
	});

	it('frees the exits of a removed line', () => {
		const fed = withExitTarget(draftOf(factory), 'x1', 'a2');
		expect(withoutLine(fed, 'a2').exits[0]).toMatchObject({ line_ids: [], detached: true });
	});
});

describe('withLink', () => {
	it.each([
		[{ kind: 'entry', id: 'e1' }, { kind: 'line', id: 'a2' }, 'entries'],
		[{ kind: 'line', id: 'a2' }, { kind: 'entry', id: 'e1' }, 'entries'],
		[{ kind: 'line', id: 'a2' }, { kind: 'exit', id: 'x1' }, 'exits'],
		[{ kind: 'exit', id: 'x1' }, { kind: 'line', id: 'a2' }, 'exits']
	] as const)('links %j and %j', (a, b, where) => {
		const draft = withLink(draftOf(factory), a, b)!;
		const node = draft[where][0];
		expect('line_ids' in node ? node.line_ids : node.line_id).toEqual('line_ids' in node ? ['a2'] : 'a2');
	});

	it.each([
		[{ kind: 'entry', id: 'e1' }, { kind: 'exit', id: 'x1' }],
		[{ kind: 'line', id: 'a1' }, { kind: 'line', id: 'a1' }],
		[{ kind: 'entry', id: 'e1' }, { kind: 'entry', id: 'e1' }]
	] as const)('refuses to link %j and %j', (a, b) => {
		expect(withLink(draftOf(factory), a, b)).toBeNull();
	});
});

describe('harness and model of an agent line', () => {
	it('forgets the model when the harness changes, keeps it when both change together', () => {
		let draft = withLineEdited(withCustomLine(draftOf(factory), 'agent'), 'new:1', {
			model: 'claude-fable-5-2'
		});
		draft = withLineEdited(draft, 'new:1', { harness: 'codex' });
		expect(draft.lines.at(-1)).toMatchObject({ harness: 'codex', model: '' });
		draft = withLineEdited(draft, 'new:1', { harness: 'gemini_cli', model: 'gemini-2.5-pro' });
		expect(draft.lines.at(-1)).toMatchObject({ harness: 'gemini_cli', model: 'gemini-2.5-pro' });
	});

	it('sends the harness and model of an agent line only', () => {
		let draft = withLineEdited(withCustomLine(draftOf(factory), 'agent'), 'new:1', {
			model: 'claude-opus-5-5'
		});
		draft = withCustomLine(draft, 'script');
		const [agent, script] = requestOf(draft).lines.slice(-2);
		expect(agent).toMatchObject({ harness: 'claude_code', model: 'claude-opus-5-5' });
		expect(script).toMatchObject({ harness: '', model: '' });
	});
});

describe('removing several nodes', () => {
	it('removes the chosen nodes of every kind and frees what they fed', () => {
		const draft = withoutNodes(draftOf(factory), [
			{ kind: 'entry', id: 'e1' },
			{ kind: 'exit', id: 'x1' },
			{ kind: 'line', id: 'a2' }
		]);
		expect(draft.entries).toEqual([]);
		expect(draft.exits).toEqual([]);
		expect(draft.lines.map((l) => l.automation_id)).toEqual(['a1', 'a3']);
	});

	it('frees an entry or an exit whose line is removed and keeps it', () => {
		const fed = withExitTarget(draftOf(factory), 'x1', 'a2');
		const draft = withoutNodes(fed, [{ kind: 'line', id: 'a2' }]);
		expect(draft.entries.map((e) => e.line_id)).toEqual(['']);
		expect(draft.exits.map((e) => e.line_ids)).toEqual([[]]);
		expect(draft.entries).toHaveLength(1);
		expect(draft.exits).toHaveLength(1);
	});

	it('forgets the removed lines in the next of the others', () => {
		const linked = withLineLinked(withLineLinked(draftOf(factory), 'a1', 'a2'), 'a3', 'a2');
		const draft = withoutNodes(linked, [{ kind: 'line', id: 'a2' }]);
		expect(draft.lines.map((l) => [l.automation_id, l.next])).toEqual([['a1', []], ['a3', []]]);
	});

	it('keeps back the lines that hold units', () => {
		const nodes = [
			{ kind: 'line', id: 'a1' },
			{ kind: 'line', id: 'a2' },
			{ kind: 'entry', id: 'e1' }
		] as const;
		const { removed, kept } = removable([...nodes], ['a2']);
		expect(kept).toEqual([{ kind: 'line', id: 'a2' }]);
		expect(removed).toEqual([nodes[0], nodes[2]]);
	});
});

describe('router lines', () => {
	function withRouter() {
		let draft = withCustomLine(draftOf(factory), 'router');
		const id = draft.lines[draft.lines.length - 1].automation_id;
		draft = withLineEdited(draft, id, {
			router: {
				mode: 'json',
				otherwise: ['a2'],
				routes: [
					{
						name: ' bug ',
						when: '',
						condition: { path: ' kind ', op: 'equals', value: 'bug' },
						to: ['a1', 'a2'],
						keep: [' title ', '']
					}
				]
			}
		});
		return { draft, id };
	}

	it('adds a router with no routes, named Router', () => {
		const draft = withCustomLine(draftOf(factory), 'router');
		const line = draft.lines[draft.lines.length - 1];
		expect(line).toMatchObject({
			kind: 'router',
			name: 'Router',
			harness: null,
			router: { mode: 'json', routes: [], otherwise: [] }
		});
		expect(lineProblem(line)).toBeNull();
	});

	it('asks an agent router for a harness and any router for complete routes', () => {
		const { draft, id } = withRouter();
		const line = draft.lines.find((l) => l.automation_id === id)!;
		expect(lineProblem(line)).toBeNull();
		expect(lineProblem({ ...line, router: { ...line.router!, routes: [{ ...line.router!.routes[0], to: [] }] } })).toBe('routes');
		expect(lineProblem({ ...line, router: { ...line.router!, mode: 'agent' }, harness: null })).toBe('harness');
	});

	it('sends the cleaned router, and the harness only for an agent router', () => {
		const { draft, id } = withRouter();
		const sent = requestOf(draft).lines.find((l) => typeof l !== 'string' && l.id === id);
		expect(sent).toMatchObject({
			kind: 'router',
			name: 'Router',
			body: '',
			harness: '',
			model: '',
			router: {
				mode: 'json',
				otherwise: ['a2'],
				routes: [
					{
						name: 'bug',
						condition: { path: 'kind', op: 'equals', value: 'bug' },
						to: ['a1', 'a2'],
						keep: ['title']
					}
				]
			}
		});
		const agent = withRouterMode(draft, id, 'agent');
		const line = agent.lines.find((l) => l.automation_id === id)!;
		expect(line).toMatchObject({ harness: 'claude_code', model: '' });
		expect(line.router!.routes[0].condition).toBeNull();
		const again = requestOf(withLineEdited(agent, id, { body: 'Pick', model: 'claude-opus-5-5' }));
		expect(again.lines.find((l) => typeof l !== 'string' && l.id === id)).toMatchObject({
			harness: 'claude_code',
			model: 'claude-opus-5-5',
			body: 'Pick'
		});
		const back = withRouterMode(withLineEdited(agent, id, { body: 'Pick' }), id, 'json');
		expect(back.lines.find((l) => l.automation_id === id)).toMatchObject({ harness: null, model: '', body: '' });
	});

	it('forgets a removed line in the routes of every router', () => {
		const { draft, id } = withRouter();
		for (const after of [
			withoutLine(draft, 'a2'),
			withoutNodes(draft, [{ kind: 'line', id: 'a2' }])
		]) {
			const router = after.lines.find((l) => l.automation_id === id)!.router!;
			expect(router.routes[0].to).toEqual(['a1']);
			expect(router.otherwise).toEqual([]);
		}
	});

	it('counts a changed route as a change', () => {
		const { draft } = withRouter();
		const saved = { ...factory, lines: draft.lines.map((l) => ({ ...l })) } as Factory;
		expect(isDirty(draft, saved)).toBe(false);
		const edited = withLineEdited(draft, draft.lines[draft.lines.length - 1].automation_id, {
			router: { mode: 'json', routes: [], otherwise: [] }
		});
		expect(isDirty(edited, saved)).toBe(true);
	});
});

describe('the form of a manual entry', () => {
	const field = { key: 'title', label: ' Title ', kind: 'text' as const, required: true, options: [] };

	it('is sent trimmed with the entry, and left out when there is none', () => {
		let draft = withEntry(draftOf(factory), 'manual', 'a1', 'Team');
		const fresh = draft.entries[draft.entries.length - 1];
		expect(fresh.form).toBeNull();
		draft = withEntryForm(draft, fresh.id, { fields: [field] });
		const [first, second] = [requestOf(draft).entries[0], requestOf(draft).entries[1]];
		expect(first).not.toHaveProperty('form');
		expect(second.form).toEqual([{ ...field, label: 'Title' }]);
	});

	it('changes the draft, and blocks saving while a field is incomplete', () => {
		const base = withEntry(draftOf(factory), 'manual', 'a1', 'Team');
		const id = base.entries[base.entries.length - 1].id;
		const withField = withEntryForm(base, id, { fields: [field] });
		expect(isDirty(withField, factory)).toBe(true);
		expect(canSave(withField)).toBe(true);
		expect(canSave(withEntryForm(base, id, { fields: [{ ...field, label: ' ' }] }))).toBe(false);
	});
});

describe('cutting a route link', () => {
	const route = { name: 'bug', when: '', condition: null, to: ['a2', 'a3'], keep: [] };
	const routed = {
		...draftOf(factory),
		lines: draftOf(factory).lines.map((l) =>
			l.automation_id === 'a1' ? { ...l, kind: 'router' as const, router: { mode: 'json' as const, routes: [route], otherwise: ['a3'] } } : l
		)
	};

	it('removes the target from the router that holds it, and only there', () => {
		const cut = withLinkCut(withLinkCut(routed, 'a1', 'bug', 'a2'), 'a1', '', 'a3');
		const router = cut.lines.find((l) => l.automation_id === 'a1')?.router;
		expect(router?.routes[0].to).toEqual(['a3']);
		expect(router?.otherwise).toEqual([]);
		expect(isDirty(cut, factory)).toBe(true);
	});

	it('leaves a line without a router unchanged', () => {
		expect(withLinkCut(routed, 'a2', 'bug', 'a3')).toEqual(routed);
	});
});

describe('relinking a link', () => {
	const route = { name: 'bug', when: '', condition: null, to: ['a2'], keep: [] };
	const base = draftOf(factory);
	const routed = {
		...base,
		lines: base.lines.map((l) =>
			l.automation_id === 'a1' ? { ...l, kind: 'router' as const, router: { mode: 'json' as const, routes: [route], otherwise: [] } } : l
		)
	};
	const routeEdge = {
		key: 'k',
		from: { kind: 'line' as const, id: 'a1' },
		to: { kind: 'line' as const, id: 'a2' },
		type: 'route' as const,
		label: 'bug',
		route: 'bug'
	};
	const entryEdge = { ...routeEdge, type: 'io' as const, from: { kind: 'entry' as const, id: 'e1' }, to: { kind: 'line' as const, id: 'a2' }, route: null };
	const exitEdge = { ...routeEdge, type: 'io' as const, from: { kind: 'line' as const, id: 'a2' }, to: { kind: 'exit' as const, id: 'x1' }, route: null };
	const chainEdge = { ...routeEdge, type: 'chain' as const, route: null };
	const targets = (d: typeof routed) => d.lines.find((l) => l.automation_id === 'a1')?.router?.routes[0].to;

	it.each([
		['route', routeEdge, ['from', 'to'], true],
		['entry', entryEdge, ['to'], true],
		['exit', exitEdge, ['from'], true],
		['chain', chainEdge, [], true]
	])('a %s link can be grabbed by %j', (_, edge, ends, removes) => {
		expect(relinkable(edge)).toEqual(ends);
		expect(removesLink(edge)).toBe(removes);
	});

	it('drops a route target on nothing: the target is removed', () => {
		expect(targets(withRelink(routed, routeEdge, 'to', null) as typeof routed)).toEqual([]);
		expect(targets(withRelink(routed, routeEdge, 'from', null) as typeof routed)).toEqual([]);
	});

	it('drops the end of a route on another line: the route sends there instead', () => {
		expect(targets(withRelink(routed, routeEdge, 'to', { kind: 'line', id: 'a3' }) as typeof routed)).toEqual(['a3']);
	});

	it.each([
		['its own target', 'to', { kind: 'line' as const, id: 'a2' }],
		['the router itself', 'to', { kind: 'line' as const, id: 'a1' }],
		['an unknown line', 'to', { kind: 'line' as const, id: 'gone' }],
		['an entry', 'to', { kind: 'entry' as const, id: 'e1' }],
		['another line by its start', 'from', { kind: 'line' as const, id: 'a3' }]
	] as const)('drops a route on %s: nothing changes', (_, end, drop) => {
		expect(withRelink(routed, routeEdge, end, drop)).toBeNull();
	});

	it('moves the line an entry or an exit is linked to, and refuses the rest', () => {
		const moved = withRelink(base, entryEdge, 'to', { kind: 'line', id: 'a3' });
		expect(moved?.entries[0].line_id).toBe('a3');
		const exitMoved = withRelink(
			{ ...base, exits: [{ id: 'x1', kind: 'merge', name: 'Merge', line_ids: ['a2'], detached: false, harness: null, model: '', body: '', at: null }] },
			exitEdge,
			'from',
			{ kind: 'line', id: 'a3' }
		);
		expect(exitMoved?.exits[0].line_ids).toEqual(['a3']);
		expect(withRelink(base, entryEdge, 'from', { kind: 'line', id: 'a3' })).toBeNull();
		expect(withRelink(base, entryEdge, 'to', { kind: 'exit', id: 'x1' })).toBeNull();
		expect(withRelink(base, chainEdge, 'to', { kind: 'line', id: 'a3' })).toBeNull();
	});
});

describe('the agent of a pull request exit', () => {
	const pr = withExit(draftOf(factory), 'pull_request', '', 'Open PR');
	const id = pr.exits[pr.exits.length - 1].id;
	const exit = (d: typeof pr) => d.exits.find((e) => e.id === id);

	it('starts with the default harness and no model, others with none', () => {
		expect(exit(pr)).toMatchObject({ harness: 'claude_code', model: '' });
		const merge = withExit(draftOf(factory), 'merge');
		expect(merge.exits[merge.exits.length - 1]).toMatchObject({ harness: null, model: '' });
	});

	it('takes a model, and forgets it when the harness changes', () => {
		const chosen = withExitAgent(pr, id, { model: 'claude-opus-5-5' });
		expect(exit(chosen)?.model).toBe('claude-opus-5-5');
		expect(exit(withExitAgent(chosen, id, { harness: 'codex' }))).toMatchObject({ harness: 'codex', model: '' });
		expect(exit(withExitAgent(chosen, id, { harness: 'claude_code' }))?.model).toBe('claude-opus-5-5');
	});

	it('is left alone on another kind of exit', () => {
		const merge = withExit(draftOf(factory), 'merge');
		const mid = merge.exits[merge.exits.length - 1].id;
		expect(withExitAgent(merge, mid, { harness: 'codex' })).toEqual(merge);
	});

	it('is sent with a pull request only, and needs a harness to be saved', () => {
		const sent = requestOf(withExitAgent(pr, id, { model: 'claude-opus-5-5' })).exits;
		expect(sent[sent.length - 1]).toMatchObject({ harness: 'claude_code', model: 'claude-opus-5-5' });
		expect(sent[0]).not.toHaveProperty('harness');
		expect(canSave(withExitAgent(pr, id, { harness: null }))).toBe(false);
		expect(canSave(pr)).toBe(true);
	});
});

describe('disconnecting an entry or an exit', () => {
	const base = draftOf(factory);
	const entryEdge = { key: 'in:e1', from: { kind: 'entry' as const, id: 'e1' }, to: { kind: 'line' as const, id: 'a2' }, type: 'io' as const, label: '', route: null };
	const exitEdge = { key: 'out:x1', from: { kind: 'line' as const, id: 'a2' }, to: { kind: 'exit' as const, id: 'x1' }, type: 'io' as const, label: '', route: null };
	const chain = { ...entryEdge, type: 'chain' as const };

	it('drops the end of an entry link on nothing: the entry feeds no line', () => {
		const cut = withUnlink({ ...base, entries: [{ ...base.entries[0], line_id: 'a2' }] }, entryEdge);
		expect(cut?.entries[0]).toMatchObject({ detached: true, line_id: '' });
		expect(isDirty(cut as typeof base, factory)).toBe(true);
	});

	it('does the same for an exit', () => {
		const withExit = { ...base, exits: [{ ...base.exits[0], id: 'x1', line_ids: ['a2'] }] };
		expect(withUnlink(withExit, exitEdge)?.exits[0]).toMatchObject({ detached: true, line_ids: [] });
	});

	it('is sent as detached, and feeding the entry again clears it', () => {
		const cut = withUnlink(base, { ...entryEdge, from: { kind: 'entry', id: 'e1' } }) as typeof base;
		expect(requestOf(cut).entries[0]).toMatchObject({ detached: true, line_id: '' });
		const again = withRelink(cut, entryEdge, 'to', { kind: 'line', id: 'a3' }) as typeof base;
		expect(again.entries[0]).toMatchObject({ detached: false, line_id: 'a3' });
		expect(requestOf(again).entries[0]).not.toHaveProperty('detached');
		expect(withLink(cut, { kind: 'entry', id: 'e1' }, { kind: 'line', id: 'a1' })?.entries[0].detached).toBe(false);
	});

	it('unlinks a link between two lines and keeps the others', () => {
		const lined = withLineLinked(withLineLinked(base, 'a1', 'a2'), 'a1', 'a3');
		const edge = { ...chain, from: { kind: 'line' as const, id: 'a1' }, to: { kind: 'line' as const, id: 'a2' } };
		expect(withUnlink(lined, edge)?.lines[0].next).toEqual(['a3']);
	});
});

describe('remapped', () => {
	const node = (id: string) => ({ id }) as never;
	const draft = (entries: string[], exits: string[], lines: string[]) =>
		({
			name: 'f',
			entries: entries.map(node),
			exits: exits.map(node),
			lines: lines.map((id) => ({ automation_id: id }) as never)
		});

	it.each<[string, { kind: 'entry' | 'exit' | 'line'; id: string }[], { kind: string; id: string }[]]>([
		['a fresh entry takes its stored id', [{ kind: 'entry', id: 'new:1' }], [{ kind: 'entry', id: 'e9' }]],
		['a stored entry keeps its id', [{ kind: 'entry', id: 'e1' }], [{ kind: 'entry', id: 'e1' }]],
		['a fresh exit takes its stored id', [{ kind: 'exit', id: 'new:1' }], [{ kind: 'exit', id: 'x9' }]],
		['a line keeps its id', [{ kind: 'line', id: 'a1' }], [{ kind: 'line', id: 'a1' }]],
		['an unknown id is dropped', [{ kind: 'entry', id: 'gone' }], []]
	])('%s', (_, picks, expected) => {
		const from = draft(['e1', 'new:1'], ['new:1'], ['a1']);
		const to = draft(['e1', 'e9'], ['x9'], ['a1']);
		expect(remapped(picks, from, to)).toEqual(expected);
	});

	it('keeps the picks when the counts differ', () => {
		const picks = [{ kind: 'entry' as const, id: 'new:1' }];
		expect(remapped(picks, draft(['new:1'], [], []), draft([], [], []))).toEqual([]);
	});
});

describe('withLineSkills', () => {
	const line = (id: string, skills: { id: string; name: string; description: string }[]) =>
		({ automation_id: id, skills }) as never;
	const skill = { id: 's1', name: 'review', description: 'Review' };

	it('sets the skills of one line only', () => {
		const draft = { name: 'f', entries: [], exits: [], lines: [line('a', []), line('b', [])] };
		const next = withLineSkills(draft, 'a', [skill]);
		expect(next.lines.map((l) => l.skills)).toEqual([[skill], []]);
	});

	it('leaves the draft alone for an unknown line', () => {
		const draft = { name: 'f', entries: [], exits: [], lines: [line('a', [])] };
		expect(withLineSkills(draft, 'z', [skill])).toEqual(draft);
	});

	it('does not make the draft dirty', () => {
		const stored = {
			id: 'f1', project_id: 'p', name: 'f', entries: [], exits: [],
			lines: [{ automation_id: 'a', kind: 'agent', name: 'A', body: '', harness: null, model: '', router: null, at: null, skills: [], next: [] }]
		} as never;
		const next = withLineSkills(draftOf(stored), 'a', [skill]);
		expect(isDirty(next, stored)).toBe(false);
	});
});


describe('explicit links between lines', () => {
	it('copies next when the draft is made', () => {
		const stored = { ...factory, lines: (factory.lines ?? []).map((l) => (l.automation_id === 'a1' ? { ...l, next: ['a2'] } : l)) };
		const draft = draftOf(stored);
		draft.lines[0].next.push('a3');
		expect(stored.lines[0].next).toEqual(['a2']);
	});

	it('links a line to several lines, then removes one link', () => {
		const two = withLineLinked(withLineLinked(draftOf(factory), 'a1', 'a2'), 'a1', 'a3');
		expect(two.lines[0].next).toEqual(['a2', 'a3']);
		expect(withLineUnlinked(two, 'a1', 'a2').lines[0].next).toEqual(['a3']);
	});

	it('lets several lines join into one', () => {
		const joined = withLineLinked(withLineLinked(draftOf(factory), 'a1', 'a3'), 'a2', 'a3');
		expect(joined.lines.map((l) => l.next)).toEqual([['a3'], ['a3'], []]);
	});

	it('refuses a link that breaks a rule and says why', () => {
		const base = withLineLinked(draftOf(factory), 'a1', 'a2');
		expect(lineLinkRefusal(base, 'a2', 'a1')).toBe('cycle');
		expect(lineLinkRefusal(base, 'a1', 'a1')).toBe('self');
		expect(withLineLinked(base, 'a2', 'a1')).toBe(base);
	});

	it('links two lines through withLink, from the first to the second', () => {
		const linked = withLink(draftOf(factory), { kind: 'line', id: 'a1' }, { kind: 'line', id: 'a3' });
		expect(linked?.lines[0].next).toEqual(['a3']);
		expect(withLink(linked as never, { kind: 'line', id: 'a3' }, { kind: 'line', id: 'a1' })).toBeNull();
	});

	it('never links a line that is added', () => {
		const added = withCustomLine(draftOf(factory), 'agent');
		expect(added.lines.map((l) => l.next)).toEqual([[], [], [], []]);
		expect(withLine(draftOf(factory), automation('a9', 'Ship')).lines[3].next).toEqual([]);
	});

	it('forgets a removed line in the next of the others', () => {
		const base = withLineLinked(withLineLinked(draftOf(factory), 'a1', 'a2'), 'a3', 'a2');
		expect(withoutLine(base, 'a2').lines.map((l) => l.next)).toEqual([[], []]);
	});

	it('creates an entry and an exit disconnected unless a line is given', () => {
		const added = withExit(withEntry(draftOf(factory), 'manual'), 'merge');
		expect(added.entries[1]).toMatchObject({ line_id: '', detached: true });
		expect(added.exits[1]).toMatchObject({ line_ids: [], detached: true });
		const fed = withExit(withEntry(draftOf(factory), 'manual', 'a1'), 'merge', 'a3');
		expect(fed.entries[1]).toMatchObject({ line_id: 'a1', detached: false });
		expect(fed.exits[1]).toMatchObject({ line_ids: ['a3'], detached: false });
	});

	it('is dirty when only a link changes, and sends next in the request', () => {
		const draft = withLineLinked(draftOf(factory), 'a1', 'a2');
		expect(isDirty(draft, factory)).toBe(true);
		const lines = requestOf(draft).lines as unknown[];
		expect(lines[0]).toMatchObject({ id: 'a1', next: ['a2'] });
		expect(lines[1]).toBe('a2');
	});
});

describe('an exit fed by several lines', () => {
	const base = { ...draftOf(factory), exits: [{ ...factory.exits![0], line_ids: ['a1'], detached: false }] };
	const edge = (from: string) => ({
		key: 'k',
		from: { kind: 'line' as const, id: from },
		to: { kind: 'exit' as const, id: 'x1' },
		type: 'io' as const,
		label: '',
		route: null
	});

	it('adds a second line and keeps the first', () => {
		const two = withExitTarget(base, 'x1', 'a2');
		expect(two.exits[0].line_ids).toEqual(['a1', 'a2']);
		expect(withExitTarget(two, 'x1', 'a2').exits[0].line_ids).toEqual(['a1', 'a2']);
	});

	it('removes one source only, and disconnects the exit when none is left', () => {
		const two = withExitTarget(base, 'x1', 'a2');
		expect(withUnlink(two, edge('a1'))?.exits[0]).toMatchObject({ line_ids: ['a2'], detached: false });
		expect(withUnlink(withUnlink(two, edge('a1')) as never, edge('a2'))?.exits[0]).toMatchObject({ line_ids: [], detached: true });
	});

	it('moves one source to another line and keeps the other source', () => {
		const two = withExitTarget(base, 'x1', 'a2');
		expect(withRelink(two, edge('a1'), 'from', { kind: 'line', id: 'a3' })?.exits[0].line_ids).toEqual(['a2', 'a3']);
	});

	it('forgets a removed line among the sources', () => {
		const two = withExitTarget(base, 'x1', 'a2');
		expect(withoutLine(two, 'a1').exits[0]).toMatchObject({ line_ids: ['a2'], detached: false });
	});

	it('sends line_ids in the request', () => {
		expect(requestOf(withExitTarget(base, 'x1', 'a2')).exits[0]).toMatchObject({ line_ids: ['a1', 'a2'] });
	});
});

describe('rebased', () => {
	const entryAt = (id: string, line: string) => ({ id, kind: 'manual', name: id, line_id: line, detached: false, form: null, at: null }) as never;
	const exitAt = (id: string, lines: string[]) =>
		({ id, kind: 'merge', name: id, line_ids: lines, detached: lines.length === 0, harness: null, model: '', body: '', at: null }) as never;
	const lineAt = (id: string, next: string[], router: unknown = null) =>
		({ automation_id: id, name: id, kind: 'agent', body: '', harness: null, model: '', router, at: null, next, skills: [] }) as never;
	const make = (entries: unknown[], exits: unknown[], lines: unknown[]) =>
		({ name: 'f', entries, exits, lines }) as never as Parameters<typeof rebased>[0];

	const sent = make([entryAt('new:1', 'new:2')], [exitAt('new:1', ['new:3'])], [lineAt('new:2', ['new:3']), lineAt('new:3', [])]);
	const saved = make([entryAt('e9', 'l2')], [exitAt('x9', ['l3'])], [lineAt('l2', ['l3']), lineAt('l3', [])]);

	it('gives the stored ids to a draft edited while the save ran, keeping the edit', () => {
		const edited = withLineLinked(
			{ ...sent, name: 'renamed', lines: sent.lines.map((l) => ({ ...l })) },
			'new:3',
			'new:3'
		);
		const current = { ...edited, name: 'renamed' };
		const next = rebased(current, sent, saved);
		expect(next.name).toBe('renamed');
		expect(next.entries.map((e) => [e.id, e.line_id])).toEqual([['e9', 'l2']]);
		expect(next.exits.map((e) => [e.id, e.line_ids])).toEqual([['x9', ['l3']]]);
		expect(next.lines.map((l) => [l.automation_id, l.next])).toEqual([['l2', ['l3']], ['l3', []]]);
	});

	it('rewrites the targets of a router', () => {
		const router = { mode: 'rules', routes: [{ name: 'r', when: '', condition: null, to: ['new:3'], keep: [] }], otherwise: ['new:2'] };
		const withRouter = make([], [], [lineAt('new:2', []), lineAt('new:3', [], router)]);
		const stored = make([], [], [lineAt('l2', []), lineAt('l3', [])]);
		const next = rebased(withRouter, withRouter, stored);
		expect(next.lines[1].router?.routes[0].to).toEqual(['l3']);
		expect(next.lines[1].router?.otherwise).toEqual(['l2']);
	});

	it('keeps a node added after the save started, with its own fresh id', () => {
		const current = { ...sent, entries: [...sent.entries, entryAt('new:2', '')] };
		const next = rebased(current, sent, saved);
		expect(next.entries.map((e) => e.id)).toEqual(['e9', 'new:2']);
	});

	it('leaves the draft alone when the counts differ', () => {
		const other = make([], [], []);
		expect(rebased(sent, sent, other)).toEqual(sent);
	});
});

describe('namedByPerson', () => {
	it.each([
		['agent', true],
		['script', true],
		['entry', true],
		['exit', true],
		['workflow', false]
	])('a new %s is named at once: %s', (kind, expected) => {
		expect(namedByPerson(kind)).toBe(expected);
	});
});

describe('the instruction of a pull request exit', () => {
	const empty = { name: 'F', entries: [], exits: [], lines: [] };
	const added = withExit(empty, 'pull_request');
	const written = withExitAgent(added, added.exits[0].id, { body: 'Reject without tests' });

	it('is saved with the exit', () => {
		expect(requestOf(written).exits[0].body).toBe('Reject without tests');
	});

	it('stops the save when too long', () => {
		const long = withExitAgent(added, added.exits[0].id, { body: 'x'.repeat(MAX_LINE_BODY + 1) });
		expect([canSave(written), canSave(long)]).toEqual([true, false]);
	});
});
