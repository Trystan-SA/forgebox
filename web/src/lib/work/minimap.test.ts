import { describe, expect, it } from 'vitest';
import { fitOf, hidden, panAt, toMini, worldOf } from './minimap';

const node = (x: number, y: number) => ({ x, y, w: 100, h: 50 });
const viewport = { x: 0, y: 0, w: 800, h: 500 };

describe('worldOf', () => {
	it('is the viewport when every node is inside it, with a margin', () => {
		const world = worldOf([node(100, 100)], viewport);
		expect(world.x).toBeLessThan(0);
		expect(world.x + world.w).toBeGreaterThan(800);
	});

	it.each([
		['to the left', node(-2000, 100), 'x'],
		['above', node(100, -1500), 'y']
	])('reaches a node %s of the viewport', (_where, far, axis) => {
		const world = worldOf([far], viewport);
		expect(world[axis as 'x' | 'y']).toBeLessThanOrEqual(far[axis as 'x' | 'y']);
	});

	it('reaches a node far right and below', () => {
		const world = worldOf([node(5000, 3000)], viewport);
		expect(world.x + world.w).toBeGreaterThanOrEqual(5100);
		expect(world.y + world.h).toBeGreaterThanOrEqual(3050);
	});
});

describe('fitOf and toMini', () => {
	it('scales the whole world into the box and centres it', () => {
		const world = { x: -100, y: -100, w: 2000, h: 1000 };
		const fit = fitOf(world, { width: 200, height: 200 });
		expect(fit.scale).toBeCloseTo(0.1);
		const mini = toMini(world, fit);
		expect(mini.w).toBeCloseTo(200);
		expect(mini.y).toBeCloseTo(50);
	});
});

describe('panAt', () => {
	it('centres the viewport on the clicked point', () => {
		const world = { x: 0, y: 0, w: 1000, h: 1000 };
		const fit = fitOf(world, { width: 100, height: 100 });
		const pan = panAt({ x: 50, y: 50 }, fit, { width: 800, height: 400 });
		expect(pan).toEqual({ x: 800 / 2 - 500, y: 400 / 2 - 500 });
	});
});

describe('panAt with nodes', () => {
	const world = { x: 0, y: 0, w: 1000, h: 1000 };
	const fit = fitOf(world, { width: 100, height: 100 });
	const nodes = [{ x: 200, y: 300, w: 100, h: 50 }, { x: 400, y: 500, w: 100, h: 50 }];
	const view = { width: 800, height: 400 };

	it.each([
		['inside the nodes', { x: 30, y: 40 }, { x: 300, y: 400 }],
		['far left and above', { x: -500, y: -500 }, { x: 200, y: 300 }],
		['far right and below', { x: 900, y: 900 }, { x: 500, y: 550 }]
	])('keeps the centre of the view among the nodes: %s', (_, point, centre) => {
		expect(panAt(point, fit, view, nodes)).toEqual({ x: 400 - centre.x, y: 200 - centre.y });
	});

	it('does not limit the view when there is no node', () => {
		expect(panAt({ x: 900, y: 900 }, fit, view, [])).toEqual({ x: 400 - 9000, y: 200 - 9000 });
	});
});

describe('hidden', () => {
	it('counts the nodes entirely outside the viewport', () => {
		expect(hidden([node(10, 10), node(-500, 0), node(900, 0), node(0, 600)], viewport)).toBe(3);
	});
});
