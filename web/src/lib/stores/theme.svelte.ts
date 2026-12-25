import { chooseTheme, storedTheme, type Theme } from '#lib/work/theme';

export const themeStore = $state({
	theme: typeof window === 'undefined' ? ('system' as Theme) : storedTheme(localStorage)
});

export function setTheme(theme: Theme): void {
	chooseTheme(theme, localStorage, document.documentElement);
	themeStore.theme = theme;
}
