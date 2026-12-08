import { describe, expect, it } from 'vitest';
import {
	PANEL_DEFAULT,
	PANEL_MAX,
	PANEL_MIN,
	clampPanel,
	draggedPanel,
	panelLimit,
	steppedPanel,
	storedPanel
} from './panel';

describe('panelLimit', () => {
	it.each<[number, number]>([
		[2000, PANEL_MAX],
		[1000, 600],
		[300, PANEL_MIN]
	])('limits a %ipx screen to %ipx', (viewport, limit) => {
		expect(panelLimit(viewport)).toBe(limit);
	});
});

describe('clampPanel', () => {
	it.each<[number, number, number]>([
		[400, 1600, 400],
		[10, 1600, PANEL_MIN],
		[5000, 1600, PANEL_MAX],
		[900, 1000, 600],
		[400.4, 1600, 400],
		[Number.NaN, 1600, PANEL_DEFAULT]
	])('clamps %f on a %ipx screen to %i', (width, viewport, expected) => {
		expect(clampPanel(width, viewport)).toBe(expected);
	});
});

describe('draggedPanel', () => {
	it.each<[number, number, number, number]>([
		[304, 1000, 900, 404],
		[404, 900, 1000, 304],
		[304, 1000, 1200, PANEL_MIN],
		[304, 1000, 0, PANEL_MAX]
	])('from %i, moving the pointer %i to %i gives %i', (start, from, to, expected) => {
		expect(draggedPanel(start, from, to, 1600)).toBe(expected);
	});
});

describe('steppedPanel', () => {
	it.each<[number, string, number]>([
		[304, 'ArrowLeft', 320],
		[304, 'ArrowRight', 288],
		[PANEL_MIN, 'ArrowRight', PANEL_MIN],
		[400, 'ArrowRight', 384],
		[400, 'Home', PANEL_MIN],
		[400, 'End', PANEL_MAX],
		[400, 'a', 400]
	])('from %i, %s gives %i', (width, key, expected) => {
		expect(steppedPanel(width, key, 1600)).toBe(expected);
	});
});

describe('storedPanel', () => {
	it.each<[string | null, number]>([
		[null, PANEL_DEFAULT],
		['', PANEL_DEFAULT],
		['abc', PANEL_DEFAULT],
		['480', 480],
		['9999', PANEL_MAX],
		['3', PANEL_MIN]
	])('reads %j as %i', (raw, expected) => {
		expect(storedPanel(raw, 1600)).toBe(expected);
	});
});
