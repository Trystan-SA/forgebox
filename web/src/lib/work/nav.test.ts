import { describe, expect, it } from 'vitest';
import type { Factory } from '#lib/api/types';
import { factoryHref, factoryLinks, HOME_PATH, shownFactory } from './nav';

const make = (id: string, name: string) => ({ id, name }) as Factory;
const factories = [make('f1', 'Product'), make('f2', 'Bugs')];

describe('shownFactory', () => {
	it.each([
		['f2', 'f2'],
		['ghost', 'f1'],
		[null, 'f1']
	])('shows %s as %s', (param, id) => {
		expect(shownFactory(factories, param)?.id).toBe(id);
	});

	it('shows nothing without a factory', () => {
		expect(shownFactory([], null)).toBeNull();
	});
});

describe('factoryLinks', () => {
	it('lists every factory in order, linked by id', () => {
		const links = factoryLinks(factories, '/factory', 'f2');
		expect(links.map((l) => [l.name, l.href])).toEqual([
			['Product', factoryHref('f1')],
			['Bugs', factoryHref('f2')]
		]);
	});

	it.each([
		['/factory', 'f2', [false, true]],
		['/factory', null, [true, false]],
		['/factory', 'ghost', [true, false]],
		['/workbench', 'f2', [false, false]]
	])('marks the current one on %s with %s', (pathname, param, active) => {
		expect(factoryLinks(factories, pathname, param).map((l) => l.active)).toEqual(active);
	});

	it('is empty without a factory', () => {
		expect(factoryLinks([], '/factory', null)).toEqual([]);
	});
});

describe('HOME_PATH', () => {
	it('is the factory screen', () => {
		expect(HOME_PATH).toBe('/factory');
	});

	it('is the path the factory links are built on', () => {
		expect(factoryHref('f1').startsWith(HOME_PATH)).toBe(true);
	});
});
