import { describe, expect, it } from 'vitest';
import { departures, flightFrames } from './flight';

const rect = (left: number, top: number, width: number, height: number) => ({ left, top, width, height });

describe('flightFrames', () => {
	it('goes from the old place and size to the new ones', () => {
		expect(flightFrames(rect(10, 20, 100, 40), rect(300, 50, 200, 60))).toEqual([
			{ left: '10px', top: '20px', width: '100px', height: '40px' },
			{ left: '300px', top: '50px', width: '200px', height: '60px' }
		]);
	});
});

describe('departures', () => {
	const from = rect(1, 2, 3, 4);

	it.each([
		['just left', 100, from],
		['left long ago', 2000, null]
	])('gives the place of a unit that %s', (_, after, expected) => {
		let now = 0;
		const left = departures(() => now);
		left.leave('u', from);
		now = after;
		expect(left.take('u')).toEqual(expected);
	});

	it('gives a place once', () => {
		const left = departures(() => 0);
		left.leave('u', from);
		left.take('u');
		expect(left.take('u')).toBeNull();
	});

	it('ignores a box that was not on screen', () => {
		const left = departures(() => 0);
		left.leave('u', rect(0, 0, 0, 0));
		expect(left.take('u')).toBeNull();
	});
});
