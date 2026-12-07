import type { Route, Router, RouterMode, RouterOp } from '#lib/api/types';

export const MAX_ROUTES = 20;
export const MAX_ROUTE_NAME = 60;

export const OPS: { value: RouterOp; label: string; operand: boolean }[] = [
	{ value: 'equals', label: 'is', operand: true },
	{ value: 'not_equals', label: 'is not', operand: true },
	{ value: 'contains', label: 'contains', operand: true },
	{ value: 'exists', label: 'exists', operand: false },
	{ value: 'missing', label: 'is missing', operand: false },
	{ value: 'greater', label: 'is above', operand: true },
	{ value: 'less', label: 'is below', operand: true }
];

export const MODES: { value: RouterMode; label: string }[] = [
	{ value: 'json', label: 'Payload' },
	{ value: 'agent', label: 'AI agent' }
];

export function needsOperand(op: RouterOp): boolean {
	return OPS.find((o) => o.value === op)?.operand ?? true;
}

export function emptyRoute(name: string, mode: RouterMode): Route {
	return {
		name,
		when: '',
		condition: mode === 'json' ? { path: '', op: 'equals', value: '' } : null,
		to: [],
		keep: []
	};
}

export function newRouter(): Router {
	return { mode: 'json', routes: [], otherwise: [] };
}

export function withMode(router: Router, mode: RouterMode): Router {
	if (router.mode === mode) return router;
	return {
		...router,
		mode,
		routes: router.routes.map((route) => ({
			...route,
			when: mode === 'agent' ? route.when : '',
			condition: mode === 'json' ? (route.condition ?? { path: '', op: 'equals', value: '' }) : null
		}))
	};
}

export function withRouteAdded(router: Router): Router {
	if (router.routes.length >= MAX_ROUTES) return router;
	const names = new Set(router.routes.map((r) => r.name));
	let number = router.routes.length + 1;
	while (names.has(`Route ${number}`)) number++;
	return { ...router, routes: [...router.routes, emptyRoute(`Route ${number}`, router.mode)] };
}

export function withRoute(router: Router, index: number, patch: Partial<Route>): Router {
	return { ...router, routes: router.routes.map((r, i) => (i === index ? { ...r, ...patch } : r)) };
}

export function withRouteRemoved(router: Router, index: number): Router {
	return { ...router, routes: router.routes.filter((_, i) => i !== index) };
}

export function withTargetToggled(targets: string[], id: string): string[] {
	return targets.includes(id) ? targets.filter((t) => t !== id) : [...targets, id];
}

export function withTargetsRemoved(router: Router, ids: string[]): Router {
	if (ids.length === 0) return router;
	const drop = (list: string[]) => list.filter((id) => !ids.includes(id));
	return {
		...router,
		routes: router.routes.map((r) => ({ ...r, to: drop(r.to) })),
		otherwise: drop(router.otherwise)
	};
}

export function withTargetAdded(router: Router, route: string, target: string): Router {
	const add = (list: string[]) => (list.includes(target) ? list : [...list, target]);
	if (route === '') return { ...router, otherwise: add(router.otherwise) };
	return { ...router, routes: router.routes.map((r) => (r.name === route ? { ...r, to: add(r.to) } : r)) };
}

export function withLinkCut(router: Router, route: string, target: string): Router {
	const drop = (list: string[]) => list.filter((id) => id !== target);
	if (route === '') return { ...router, otherwise: drop(router.otherwise) };
	return { ...router, routes: router.routes.map((r) => (r.name === route ? { ...r, to: drop(r.to) } : r)) };
}

export function targetsOf(router: Router): string[] {
	return [...new Set([...router.routes.flatMap((r) => r.to), ...router.otherwise])];
}

export function keepText(keep: string[]): string {
	return keep.join('\n');
}

export function keepOf(text: string): string[] {
	return text.split('\n');
}

export function routeProblem(router: Router, index: number): string | null {
	const route = router.routes[index];
	const name = route.name.trim();
	if (name === '') return 'Name the route';
	if ([...name].length > MAX_ROUTE_NAME) return 'Name is too long';
	if (router.routes.some((r, i) => i !== index && r.name.trim() === name)) return 'Name is used twice';
	if (router.mode === 'json') {
		const condition = route.condition;
		if (!condition || condition.path.trim() === '') return 'Give the path to read';
		if (/\.\.|\.$|\s/.test(condition.path.trim())) return 'The path is not valid';
		if (needsOperand(condition.op)) {
			if (condition.value.trim() === '') return 'Give the value to compare';
			if ((condition.op === 'greater' || condition.op === 'less') && Number.isNaN(Number(condition.value))) {
				return 'Compare with a number';
			}
		}
	}
	const kept = route.keep.map((k) => k.trim()).filter((k) => k !== '');
	if (kept.some((k) => /[[\]]|^\$|\.\.|\.$|\s/.test(k))) return 'Keep names keys only, like user.name';
	if (route.to.length === 0) return 'Choose a node to send to';
	return null;
}

export function routerProblem(router: Router): string | null {
	for (let index = 0; index < router.routes.length; index++) {
		const problem = routeProblem(router, index);
		if (problem) return `${router.routes[index].name.trim() || `Route ${index + 1}`}: ${problem}`;
	}
	return null;
}

export function cleanRouter(router: Router): Router {
	return {
		mode: router.mode,
		routes: router.routes.map((r) => ({
			name: r.name.trim(),
			when: router.mode === 'agent' ? r.when.trim() : '',
			condition:
				router.mode === 'json' && r.condition
					? {
							path: r.condition.path.trim(),
							op: r.condition.op,
							value: needsOperand(r.condition.op) ? r.condition.value : ''
						}
					: null,
			to: r.to,
			keep: r.keep.map((k) => k.trim()).filter((k) => k !== '')
		})),
		otherwise: router.otherwise
	};
}
