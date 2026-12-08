import { describe, expect, it } from 'vitest';
import { linkRefusal, linkedLines, refusalMessage, unlinkedLines, withoutLinksTo, type LinkLine } from './links';

const line = (id: string, next: string[] = [], router = false): LinkLine => ({
	automation_id: id,
	next,
	router: router ? ({ mode: 'rules', routes: [], otherwise: [] } as never) : null
});

describe('linkRefusal', () => {
	const lines = [line('a', ['b']), line('b', ['c']), line('c'), line('r', [], true), line('d')];

	it.each<[string, string, string, ReturnType<typeof linkRefusal>]>([
		['a new branch', 'a', 'd', null],
		['a join', 'd', 'c', null],
		['an unknown target', 'a', 'zzz', 'unknown'],
		['an unknown source', 'zzz', 'a', 'unknown'],
		['itself', 'a', 'a', 'self'],
		['twice', 'a', 'b', 'twice'],
		['from a router', 'r', 'a', 'router'],
		['a direct cycle', 'b', 'a', 'cycle'],
		['a long cycle', 'c', 'a', 'cycle']
	])('%s', (_name, from, to, expected) => {
		expect(linkRefusal(lines, from, to)).toBe(expected);
	});

	it('checks in the order of the rules: unknown, itself, twice, router, cycle', () => {
		expect(linkRefusal(lines, 'zzz', 'zzz')).toBe('unknown');
		expect(linkRefusal([line('r', ['a'], true), line('a')], 'r', 'a')).toBe('twice');
		expect(linkRefusal([line('r', [], true), line('a', ['r'])], 'r', 'a')).toBe('router');
	});
});

describe('linkedLines and unlinkedLines', () => {
	const lines = [line('a', ['b']), line('b'), line('c')];

	it('adds a link and keeps the others', () => {
		expect(linkedLines(lines, 'a', 'c')?.map((l) => l.next)).toEqual([['b', 'c'], [], []]);
	});

	it('refuses by returning null', () => {
		expect(linkedLines(lines, 'a', 'b')).toBeNull();
	});

	it('removes only the named link', () => {
		const two = [line('a', ['b', 'c']), line('b'), line('c')];
		expect(unlinkedLines(two, 'a', 'b').map((l) => l.next)).toEqual([['c'], [], []]);
	});

	it('forgets a removed line in every next', () => {
		const joined = [line('a', ['c']), line('b', ['c']), line('c')];
		expect(withoutLinksTo(joined, 'c').map((l) => l.next)).toEqual([[], [], []]);
	});
});

describe('refusalMessage', () => {
	it.each<[NonNullable<ReturnType<typeof linkRefusal>>, string]>([
		['unknown', 'That node is not in the factory.'],
		['self', 'A node cannot link to itself.'],
		['twice', 'These nodes are already linked.'],
		['router', 'A router leads by its routes.'],
		['cycle', 'That link would make a loop.']
	])('%s', (refusal, message) => {
		expect(refusalMessage(refusal)).toBe(message);
	});
});
