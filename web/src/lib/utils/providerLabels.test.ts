import { describe, it, expect } from 'vitest';
import type { Provider, ProviderType } from '#lib/api/types';
import { providerLabel } from './providerLabels';

function provider(name: string, providerType?: string): Provider {
	return {
		name,
		version: '1.0.0',
		type: 'provider',
		builtin: false,
		provider_type: providerType as ProviderType | undefined
	};
}

describe('providerLabel', () => {
	it.each([
		['anthropic-api', 'Anthropic (API)'],
		['openai', 'OpenAI'],
		['ollama', 'Ollama']
	])('labels %s as %s', (providerType, expected) => {
		expect(providerLabel(provider('registry-key', providerType))).toBe(expected);
	});

	it.each([
		['no type', undefined],
		['a removed type', 'anthropic-subscription'],
		['the removed legacy type', 'anthropic']
	])('falls back to the name for %s', (_name, providerType) => {
		expect(providerLabel(provider('registry-key', providerType))).toBe('registry-key');
	});
});
