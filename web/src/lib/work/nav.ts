import type { Factory } from '#lib/api/types';

export interface FactoryLink {
	name: string;
	href: string;
	icon: string;
	active: boolean;
}

export const HOME_PATH = '/factory';

export function isEditor(pathname: string): boolean {
	return /^\/apps\/[^/]+$/.test(pathname);
}

export function isFullscreen(pathname: string, params: Pick<URLSearchParams, 'has'>): boolean {
	return (
		pathname.startsWith('/workbench') ||
		pathname === '/factory' ||
		isEditor(pathname) ||
		(pathname === '/work' && params.has('unit'))
	);
}

export function factoryHref(id: string): string {
	return `${HOME_PATH}?factory=${id}`;
}

export function shownFactory(factories: Factory[], param: string | null): Factory | null {
	return factories.find((f) => f.id === param) ?? factories[0] ?? null;
}

export function factoryLinks(
	factories: Factory[],
	pathname: string,
	param: string | null
): FactoryLink[] {
	const current = pathname === '/factory' ? shownFactory(factories, param)?.id : undefined;
	return factories.map((f) => ({
		name: f.name,
		href: factoryHref(f.id),
		icon: '',
		active: f.id === current
	}));
}
