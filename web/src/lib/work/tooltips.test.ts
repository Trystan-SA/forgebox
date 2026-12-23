import { describe, expect, it } from 'vitest';
import history from '#lib/components/work/UnitHistory.svelte?raw';
import loadError from '#lib/components/LoadError.svelte?raw';
import allWork from '../../routes/(app)/work/+page.svelte?raw';

function buttonTags(source: string): string[] {
	return [...source.matchAll(/<button\b/g)].map(({ index }) => {
		let depth = 0;
		let end = index;
		while (end < source.length && (depth > 0 || source[end] !== '>')) {
			if (source[end] === '{') depth += 1;
			if (source[end] === '}') depth -= 1;
			end += 1;
		}
		return source.slice(index, end + 1);
	});
}

describe('every button has a tooltip', () => {
	it.each([
		['the history of a unit', history],
		['all work', allWork],
		['a load error', loadError]
	])('%s', (_, source) => {
		const tags = buttonTags(source);
		expect(tags.length).toBeGreaterThan(0);
		expect(tags.filter((tag) => !/\stitle[={]/.test(tag))).toEqual([]);
	});
});
