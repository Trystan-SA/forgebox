import { describe, expect, it } from 'vitest';
import type { Route, Router } from '#lib/api/types';
import {
	cleanRouter,
	emptyRoute,
	keepOf,
	keepText,
	newRouter,
	routeProblem,
	routerProblem,
	targetsOf,
	withLinkCut,
	withMode,
	withRoute,
	withRouteAdded,
	withRouteRemoved,
	withTargetToggled,
	withTargetsRemoved
} from './router';

function json(routes: Partial<Route>[]): Router {
	return {
		mode: 'json',
		otherwise: [],
		routes: routes.map((r, i) => ({
			...emptyRoute(`r${i}`, 'json'),
			condition: { path: 'kind', op: 'equals', value: 'bug' },
			to: ['a2'],
			...r
		}))
	};
}

describe('router drafts', () => {
	it('adds routes with a fresh name until the limit', () => {
		let router = newRouter();
		router = withRouteAdded(router);
		router = withRoute(router, 0, { name: 'Route 2' });
		router = withRouteAdded(router);
		expect(router.routes.map((r) => r.name)).toEqual(['Route 2', 'Route 3']);
		expect(router.routes[1].condition).toEqual({ path: '', op: 'equals', value: '' });
		for (let i = 0; i < 30; i++) router = withRouteAdded(router);
		expect(router.routes).toHaveLength(20);
	});

	it('drops what the other mode reads when the mode changes and brings it back empty', () => {
		const agent = withMode(
			json([{ name: 'bug', condition: { path: 'k', op: 'exists', value: '' }, keep: ['t'] }]),
			'agent'
		);
		expect(agent.routes[0]).toMatchObject({ condition: null, when: '', keep: ['t'], to: ['a2'] });
		const back = withMode(
			{ ...agent, routes: [{ ...agent.routes[0], when: 'when it is a bug' }] },
			'json'
		);
		expect(back.routes[0].when).toBe('');
		expect(back.routes[0].condition).toEqual({ path: '', op: 'equals', value: '' });
		expect(withMode(back, 'json')).toBe(back);
	});

	it('removes a route and toggles a target', () => {
		const router = json([{}, { name: 'second' }]);
		expect(withRouteRemoved(router, 0).routes.map((r) => r.name)).toEqual(['second']);
		expect(withTargetToggled(['a'], 'b')).toEqual(['a', 'b']);
		expect(withTargetToggled(['a', 'b'], 'a')).toEqual(['b']);
	});

	it('forgets a removed node everywhere and lists the targets once', () => {
		const router = { ...json([{ to: ['a2', 'a3'] }, { to: ['a3'] }]), otherwise: ['a3', 'a4'] };
		expect(targetsOf(router)).toEqual(['a2', 'a3', 'a4']);
		const after = withTargetsRemoved(router, ['a3']);
		expect(after.routes.map((r) => r.to)).toEqual([['a2'], []]);
		expect(after.otherwise).toEqual(['a4']);
		expect(withTargetsRemoved(router, [])).toBe(router);
	});

	it('keeps one path per line', () => {
		expect(keepText(['title', 'user.name'])).toBe('title\nuser.name');
		expect(keepOf('title\nuser.name\n')).toEqual(['title', 'user.name', '']);
		expect(keepOf(keepText([]))).toEqual(['']);
	});
});

describe('router problems', () => {
	it.each([
		[{ name: ' ' }, 'Name the route'],
		[{ name: 'n'.repeat(61) }, 'Name is too long'],
		[{ condition: null }, 'Give the path to read'],
		[{ condition: { path: ' ', op: 'equals', value: 'x' } }, 'Give the path to read'],
		[{ condition: { path: 'a..b', op: 'equals', value: 'x' } }, 'The path is not valid'],
		[{ condition: { path: 'a b', op: 'equals', value: 'x' } }, 'The path is not valid'],
		[{ condition: { path: 'a', op: 'equals', value: ' ' } }, 'Give the value to compare'],
		[{ condition: { path: 'a', op: 'greater', value: 'many' } }, 'Compare with a number'],
		[{ keep: ['a[0]'] }, 'Keep names keys only, like user.name'],
		[{ keep: ['$'] }, 'Keep names keys only, like user.name'],
		[{ to: [] }, 'Choose a node to send to']
	] as [Partial<Route>, string][])('flags %o as "%s"', (patch, problem) => {
		expect(routeProblem(json([patch]), 0)).toBe(problem);
	});

	it.each([
		[{ condition: { path: 'a', op: 'exists', value: '' } }],
		[{ condition: { path: '$.a.b[0]', op: 'greater', value: '2.5' } }],
		[{ keep: ['title', '', 'user.name'] }]
	] as [Partial<Route>][])('accepts %o', (patch) => {
		expect(routeProblem(json([patch]), 0)).toBeNull();
	});

	it('flags a repeated name and names the route in the first problem', () => {
		const router = json([{ name: 'bug' }, { name: 'bug' }]);
		expect(routeProblem(router, 1)).toBe('Name is used twice');
		expect(routerProblem(router)).toBe('bug: Name is used twice');
		expect(routerProblem(json([{ to: [] }]))).toBe('r0: Choose a node to send to');
		expect(routerProblem(json([{}]))).toBeNull();
		expect(routerProblem(newRouter())).toBeNull();
	});

	it('does not ask an agent route for a condition', () => {
		const agent = withMode(json([{}]), 'agent');
		expect(routeProblem(agent, 0)).toBeNull();
	});
});

describe('cleanRouter', () => {
	it('trims names and paths, drops blank keeps and what the mode does not read', () => {
		const router = json([
			{
				name: ' bug ',
				condition: { path: ' kind ', op: 'exists', value: 'ignored' },
				keep: [' title ', ' ']
			}
		]);
		expect(cleanRouter(router).routes[0]).toEqual({
			name: 'bug',
			when: '',
			condition: { path: 'kind', op: 'exists', value: '' },
			to: ['a2'],
			keep: ['title']
		});
		const agent = cleanRouter({
			...withMode(json([{ when: 'x' }]), 'agent'),
			routes: [{ ...emptyRoute(' go ', 'agent'), when: ' now ', to: ['a2'] }]
		});
		expect(agent.routes[0]).toMatchObject({ name: 'go', when: 'now', condition: null });
	});
});

describe('withLinkCut', () => {
	const base = (): Router => ({ ...json([{ name: 'bug', to: ['a2', 'a3'] }, { name: 'idea', to: ['a2'] }]), otherwise: ['a2', 'a3'] });

	it.each([
		['one route target only', 'bug', 'a2', [['a3'], ['a2']], ['a2', 'a3']],
		['the other route target', 'idea', 'a2', [['a2', 'a3'], []], ['a2', 'a3']],
		['an otherwise target', '', 'a3', [['a2', 'a3'], ['a2']], ['a2']],
		['an unknown route', 'nope', 'a2', [['a2', 'a3'], ['a2']], ['a2', 'a3']]
	])('cuts %s', (_, route, target, to, otherwise) => {
		const cut = withLinkCut(base(), route, target);
		expect(cut.routes.map((r) => r.to)).toEqual(to);
		expect(cut.otherwise).toEqual(otherwise);
	});
});
