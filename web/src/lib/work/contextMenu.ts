export const MENU_MARGIN = 8;

export interface Point {
	x: number;
	y: number;
}

export interface Size {
	width: number;
	height: number;
}

export function menuAnchor(
	event: { clientX: number; clientY: number },
	box: { left: number; bottom: number }
): Point {
	const keyboard = event.clientX === 0 && event.clientY === 0;
	return keyboard ? { x: box.left, y: box.bottom } : { x: event.clientX, y: event.clientY };
}

export function menuPosition(at: Point, menu: Size, view: Size): Point {
	const x = Math.min(at.x, view.width - menu.width - MENU_MARGIN);
	const y = Math.min(at.y, view.height - menu.height - MENU_MARGIN);
	return { x: Math.max(MENU_MARGIN, x), y: Math.max(MENU_MARGIN, y) };
}
