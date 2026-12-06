import { describe, it, expect, beforeEach } from 'vitest';
import { closeTarget, rememberLocation, resetLocation } from './settingsReturn';

describe('settingsReturn', () => {
	beforeEach(() => resetLocation());

	it('falls back to the factory when nothing was visited', () => {
		expect(closeTarget()).toBe('/factory');
	});

	it.each([
		['/workbench/abc', '/workbench/abc'],
		['/agents?sharing=team', '/agents?sharing=team'],
		['/apps#top', '/apps#top']
	])('returns to %s', (path, expected) => {
		rememberLocation(new URL(path, 'http://localhost'));
		expect(closeTarget()).toBe(expected);
	});

	it.each(['/settings', '/settings?tab=team'])('ignores %s', (path) => {
		rememberLocation(new URL('/workbench/abc', 'http://localhost'));
		rememberLocation(new URL(path, 'http://localhost'));
		expect(closeTarget()).toBe('/workbench/abc');
	});

	it('keeps the latest visited location', () => {
		rememberLocation(new URL('/agents', 'http://localhost'));
		rememberLocation(new URL('/apps', 'http://localhost'));
		expect(closeTarget()).toBe('/apps');
	});
});
