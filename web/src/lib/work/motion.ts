export const PANEL_MS = 220;
export const PANE_MS = 150;

export function motionMs(ms: number, reduced: boolean): number {
	return reduced ? 0 : ms;
}

export function prefersReducedMotion(): boolean {
	return typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}
