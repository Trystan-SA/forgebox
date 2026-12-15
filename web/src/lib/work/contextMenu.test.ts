import { describe, it, expect } from 'vitest';
import { MENU_MARGIN, menuAnchor, menuPosition } from './contextMenu';

const view = { width: 1000, height: 800 };
const menu = { width: 200, height: 100 };

describe('menuAnchor', () => {
	const box = { left: 40, bottom: 90 };

	it.each([
		['opens at the pointer', { clientX: 12, clientY: 34 }, { x: 12, y: 34 }],
		['opens under the element from the keyboard', { clientX: 0, clientY: 0 }, { x: 40, y: 90 }]
	])('%s', (_name, event, expected) => {
		expect(menuAnchor(event, box)).toEqual(expected);
	});
});

describe('menuPosition', () => {
	it.each([
		['opens at the pointer', { x: 300, y: 200 }, { x: 300, y: 200 }],
		['moves left past the right edge', { x: 950, y: 200 }, { x: 792, y: 200 }],
		['moves up past the bottom edge', { x: 300, y: 780 }, { x: 300, y: 692 }],
		['stays inside the top left corner', { x: -20, y: -5 }, { x: MENU_MARGIN, y: MENU_MARGIN }]
	])('%s', (_name, at, expected) => {
		expect(menuPosition(at, menu, view)).toEqual(expected);
	});

	it('pins to the margin when the menu is larger than the view', () => {
		expect(menuPosition({ x: 50, y: 50 }, { width: 2000, height: 2000 }, view)).toEqual({
			x: MENU_MARGIN,
			y: MENU_MARGIN
		});
	});
});
