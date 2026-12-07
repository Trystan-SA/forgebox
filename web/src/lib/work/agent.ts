import type { HarnessInfo, HarnessKind, HarnessModel } from '#lib/api/types';

export interface Agent {
	harness: HarnessKind;
	text: string;
}

export function agentOf(
	harnesses: HarnessInfo[],
	harness: HarnessKind | null,
	model: string
): Agent | null {
	if (!harness || model === '') return null;
	const info = harnesses.find((h) => h.id === harness);
	const label = info?.label ?? harness;
	const modelLabel = info?.models.find((m) => m.id === model)?.label ?? model;
	return { harness, text: `${label} · ${modelLabel}` };
}

export function modelsOf(harnesses: HarnessInfo[], harness: HarnessKind | null): HarnessModel[] {
	return harnesses.find((h) => h.id === harness)?.models ?? [];
}

export const LEVELS = 3;

export function barsOf(level: number): boolean[] {
	const filled = Math.min(LEVELS, Math.max(0, Math.round(level)));
	return Array.from({ length: LEVELS }, (_, i) => i < filled);
}

export function ratingText(model: Pick<HarnessModel, 'cost' | 'intelligence'>): string {
	return `Intelligence ${model.intelligence} of ${LEVELS}, cost ${model.cost} of ${LEVELS}`;
}

export function summaryOf(harnesses: HarnessInfo[], harness: HarnessKind | null, model: string): string {
	if (!harness) return 'Choose an agent';
	const info = harnesses.find((h) => h.id === harness);
	const modelLabel = model === '' ? 'Default' : (info?.models.find((m) => m.id === model)?.label ?? model);
	return `${info?.label ?? harness} · ${modelLabel}`;
}
