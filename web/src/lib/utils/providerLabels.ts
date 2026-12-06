import type { Provider, ProviderType } from '#lib/api/types';

const PROVIDER_TYPE_LABELS: Record<ProviderType, string> = {
	'anthropic-api': 'Anthropic (API)',
	openai: 'OpenAI',
	ollama: 'Ollama'
};

export function providerLabel(p: Provider): string {
	if (p.provider_type && PROVIDER_TYPE_LABELS[p.provider_type]) {
		return PROVIDER_TYPE_LABELS[p.provider_type];
	}
	return p.name;
}
