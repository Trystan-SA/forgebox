import type { UnitRecord, Usage } from '#lib/api/types';
import { preview } from '#lib/work/journal';

export interface Call {
	id: string;
	tools: string[];
	usage: Usage;
}

export interface Spend {
	calls: Call[];
	other: Usage | null;
	total: Usage | null;
}

function sum(usages: Usage[]): Usage | null {
	if (!usages.length) return null;
	return usages.reduce((total, one) => ({
		input_tokens: total.input_tokens + one.input_tokens,
		cache_write_tokens: total.cache_write_tokens + one.cache_write_tokens,
		cache_read_tokens: total.cache_read_tokens + one.cache_read_tokens,
		output_tokens: total.output_tokens + one.output_tokens
	}));
}

export function spendOf(records: UnitRecord[]): Spend {
	const responses: Call[] = [];
	for (const record of records) {
		if (record.usage) responses.push({ id: record.id, tools: [], usage: record.usage });
		if (record.kind === 'action') responses.at(-1)?.tools.push(preview(record.text));
	}
	const calls = responses.filter((response) => response.tools.length);
	return {
		calls,
		other: sum(responses.filter((response) => !response.tools.length).map((response) => response.usage)),
		total: sum(responses.map((response) => response.usage))
	};
}
