import { describe, expect, it } from 'vitest';
import history from '#lib/components/work/UnitHistory.svelte?raw';
import records from '#lib/components/work/UnitRecords.svelte?raw';
import changes from '#lib/components/work/UnitChanges.svelte?raw';
import graph from '#lib/components/work/FactoryGraph.svelte?raw';
import trail from '#lib/components/work/StepTrail.svelte?raw';
import toolbar from '#lib/components/work/FactoryToolbar.svelte?raw';
import preview from '#lib/components/work/UnitPreview.svelte?raw';
import doctor from '#lib/components/work/UnitDoctor.svelte?raw';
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

describe('a unit in a factory opens its inspection page', () => {
	it.each([
		['its box in the graph', graph],
		['its row in All work', allWork]
	])('%s', (_, source) => {
		expect(source).toContain('href={unitHref(unit)}');
	});
});

describe('every button has a tooltip', () => {
	it.each([
		['the history of a unit', history],
		['all work', allWork],
		['the views of a unit', records],
		['the preview of a unit', preview],
		['the advice of a unit', doctor],
		['the changes of a unit', changes],
		['the steps of a run', trail],
		['a load error', loadError],
		['the factory toolbar', toolbar]
	])('%s', (_, source) => {
		const tags = buttonTags(source);
		expect(tags.length).toBeGreaterThan(0);
		expect(tags.filter((tag) => !/\stitle[={]/.test(tag))).toEqual([]);
	});
});
