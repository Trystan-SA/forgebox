import { readdirSync, readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { THEME_KEY, chooseTheme, parseTheme, storedTheme, themes } from './theme';

const source = new URL('../../', import.meta.url);
const read = (path: string) => readFileSync(new URL(path, source), 'utf8');

function memory(initial: Record<string, string> = {}) {
	const values = new Map(Object.entries(initial));
	return {
		getItem: (key: string) => values.get(key) ?? null,
		setItem: (key: string, value: string) => void values.set(key, value)
	};
}

function palette(name: 'light' | 'dark'): string[] {
	const theme = read('lib/styles/_theme.scss');
	const block = theme.split(`@mixin ${name} {`)[1].split('}')[0];
	return [...block.matchAll(/--([a-z]+-\d+|[a-z]+-[a-z]+-[a-z]+):/g)].map((match) => match[1]).sort();
}

describe('theme', () => {
	it('offers System, Light and Dark', () => {
		expect(themes.map((theme) => theme.label)).toEqual(['System', 'Light', 'Dark']);
	});

	it.each([
		['light', 'light'],
		['dark', 'dark'],
		['system', 'system'],
		[null, 'system'],
		['', 'system'],
		['sepia', 'system']
	])('reads %s as %s', (value, theme) => {
		expect(parseTheme(value)).toBe(theme);
	});

	it.each([
		['light', 'light'],
		['dark', 'dark'],
		['system', undefined]
	] as const)('keeps %s and marks the page', (theme, mark) => {
		const storage = memory();
		const root = { dataset: { theme: 'dark' } as Record<string, string | undefined> };
		chooseTheme(theme, storage, root);
		expect(storedTheme(storage)).toBe(theme);
		expect(root.dataset.theme).toBe(mark);
	});

	it('applies the stored theme before the first paint under the same key', () => {
		expect(read('app.html')).toContain(`localStorage.getItem('${THEME_KEY}')`);
	});

	it('defines the same colours in both palettes', () => {
		expect(palette('light').length).toBeGreaterThan(0);
		expect(palette('dark')).toEqual(palette('light'));
	});

	it('defines every colour a token names', () => {
		const named = [...read('lib/styles/_variables.scss').matchAll(/var\(--([a-z0-9-]+)\)/g)];
		expect(named.map((match) => match[1]).sort()).toEqual(palette('light'));
	});

	it('never computes a themed colour with rgba', () => {
		const styled = readdirSync(source, { recursive: true, encoding: 'utf8' }).filter((path) =>
			/\.(svelte|scss)$/.test(path)
		);
		const themed = /rgba\(\s*\$(neutral|primary|success|warning|error|info|teal|tag)-/;
		expect(styled.filter((path) => themed.test(read(path)))).toEqual([]);
	});
});
