export type Theme = 'system' | 'light' | 'dark';

export const THEME_KEY = 'forgebox_theme';

export const themes: readonly { value: Theme; label: string }[] = [
	{ value: 'system', label: 'System' },
	{ value: 'light', label: 'Light' },
	{ value: 'dark', label: 'Dark' }
];

export function parseTheme(value: unknown): Theme {
	return themes.find((theme) => theme.value === value)?.value ?? 'system';
}

export function storedTheme(storage: Pick<Storage, 'getItem'>): Theme {
	return parseTheme(storage.getItem(THEME_KEY));
}

export function chooseTheme(
	theme: Theme,
	storage: Pick<Storage, 'setItem'>,
	root: { dataset: Record<string, string | undefined> }
): void {
	storage.setItem(THEME_KEY, theme);
	if (theme === 'system') delete root.dataset.theme;
	else root.dataset.theme = theme;
}
