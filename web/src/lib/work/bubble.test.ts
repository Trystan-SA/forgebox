import { describe, expect, it } from 'vitest';
import { placeBubble } from './bubble';

const size = { width: 200, height: 100 };
const view = { width: 1000, height: 600 };

describe('placeBubble', () => {
	it.each([
		['under the figure', { left: 300, top: 100, bottom: 120 }, view, { left: 300, top: 126 }],
		['back inside the right edge', { left: 950, top: 100, bottom: 120 }, view, { left: 792, top: 126 }],
		['above when there is no room under', { left: 300, top: 560, bottom: 580 }, view, { left: 300, top: 454 }],
		['inside a window narrower than it', { left: 50, top: 10, bottom: 30 }, { width: 180, height: 600 }, { left: 8, top: 36 }]
	])('puts it %s', (_, anchor, window, expected) => {
		expect(placeBubble(anchor, size, window)).toEqual(expected);
	});
});
