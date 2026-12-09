import { describe, expect, it } from 'vitest';
import { PANE_MS, PANEL_MS, motionMs } from './motion';

describe('motionMs', () => {
	it.each([
		[PANEL_MS, false, PANEL_MS],
		[PANE_MS, false, PANE_MS],
		[PANEL_MS, true, 0],
		[PANE_MS, true, 0]
	])('plays %i ms as %i when reduced motion is %s', (ms, reduced, expected) => {
		expect(motionMs(ms, reduced)).toBe(expected);
	});
});
