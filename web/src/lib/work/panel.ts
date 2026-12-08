export const PANEL_DEFAULT = 304;
export const PANEL_MIN = 256;
export const PANEL_MAX = 720;
export const PANEL_STEP = 16;
export const PANEL_SHARE = 0.6;

export function panelLimit(viewport: number): number {
	return Math.max(PANEL_MIN, Math.min(PANEL_MAX, Math.floor(viewport * PANEL_SHARE)));
}

export function clampPanel(width: number, viewport: number): number {
	if (!Number.isFinite(width)) return PANEL_DEFAULT;
	return Math.min(panelLimit(viewport), Math.max(PANEL_MIN, Math.round(width)));
}

export function draggedPanel(start: number, from: number, to: number, viewport: number): number {
	return clampPanel(start + (from - to), viewport);
}

export function steppedPanel(width: number, key: string, viewport: number): number {
	switch (key) {
		case 'ArrowLeft':
			return clampPanel(width + PANEL_STEP, viewport);
		case 'ArrowRight':
			return clampPanel(width - PANEL_STEP, viewport);
		case 'Home':
			return PANEL_MIN;
		case 'End':
			return panelLimit(viewport);
		default:
			return width;
	}
}

export function storedPanel(raw: string | null, viewport: number): number {
	if (raw === null || raw.trim() === '') return PANEL_DEFAULT;
	return clampPanel(Number(raw), viewport);
}
