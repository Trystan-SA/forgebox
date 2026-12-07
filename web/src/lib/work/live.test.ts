import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { poll, type Page } from './live';

function page(state: DocumentVisibilityState = 'visible') {
	let listener: (() => void) | null = null;
	const fake: Page & { show(): void; hide(): void } = {
		visibilityState: state,
		addEventListener: (_, l) => {
			listener = l;
		},
		removeEventListener: () => {
			listener = null;
		},
		show() {
			(this as { visibilityState: string }).visibilityState = 'visible';
			listener?.();
		},
		hide() {
			(this as { visibilityState: string }).visibilityState = 'hidden';
		}
	};
	return { fake, listening: () => listener !== null };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe('poll', () => {
	it('loads on every interval while the page is visible', async () => {
		const load = vi.fn().mockResolvedValue(undefined);
		const stop = poll({ every: 3000, load, onFailure: vi.fn() }, page().fake);
		await vi.advanceTimersByTimeAsync(9000);
		expect(load).toHaveBeenCalledTimes(3);
		stop();
	});

	it('does not load while hidden, and loads at once when the page comes back', async () => {
		const load = vi.fn().mockResolvedValue(undefined);
		const { fake } = page();
		const stop = poll({ every: 3000, load, onFailure: vi.fn() }, fake);
		fake.hide();
		await vi.advanceTimersByTimeAsync(9000);
		expect(load).not.toHaveBeenCalled();
		fake.show();
		await vi.advanceTimersByTimeAsync(0);
		expect(load).toHaveBeenCalledTimes(1);
		stop();
	});

	it('skips a tick while paused', async () => {
		const load = vi.fn().mockResolvedValue(undefined);
		let paused = true;
		const stop = poll({ every: 1000, load, onFailure: vi.fn(), paused: () => paused }, page().fake);
		await vi.advanceTimersByTimeAsync(3000);
		expect(load).not.toHaveBeenCalled();
		paused = false;
		await vi.advanceTimersByTimeAsync(1000);
		expect(load).toHaveBeenCalledTimes(1);
		stop();
	});

	it('never overlaps two loads', async () => {
		let release: () => void = () => {};
		const load = vi.fn(() => new Promise<void>((resolve) => (release = resolve)));
		const stop = poll({ every: 1000, load, onFailure: vi.fn() }, page().fake);
		await vi.advanceTimersByTimeAsync(5000);
		expect(load).toHaveBeenCalledTimes(1);
		release();
		await vi.advanceTimersByTimeAsync(1000);
		expect(load).toHaveBeenCalledTimes(2);
		stop();
	});

	it('reports a failure once, until a load succeeds again', async () => {
		const boom = new Error('down');
		const load = vi
			.fn()
			.mockRejectedValueOnce(boom)
			.mockRejectedValueOnce(boom)
			.mockResolvedValueOnce(undefined)
			.mockRejectedValueOnce(boom);
		const onFailure = vi.fn();
		const stop = poll({ every: 1000, load, onFailure }, page().fake);
		await vi.advanceTimersByTimeAsync(2000);
		expect(onFailure).toHaveBeenCalledTimes(1);
		await vi.advanceTimersByTimeAsync(2000);
		expect(onFailure).toHaveBeenCalledTimes(2);
		expect(onFailure).toHaveBeenCalledWith(boom);
		stop();
	});

	it('stops for good', async () => {
		const load = vi.fn().mockResolvedValue(undefined);
		const { fake, listening } = page();
		const stop = poll({ every: 1000, load, onFailure: vi.fn() }, fake);
		stop();
		await vi.advanceTimersByTimeAsync(5000);
		expect(load).not.toHaveBeenCalled();
		expect(listening()).toBe(false);
	});
});
