import type { Advice, AdviceAxis, Diagnosis, DoctorProvider, UnitRun } from '#lib/api/types';
import { tokensLabel } from '#lib/work/run';

const AXES: [AdviceAxis, string][] = [
	['speed', 'Speed'],
	['cost', 'Cost'],
	['human_intervention', 'Human intervention'],
	['quality', 'Quality']
];

const TARGETS: Record<Advice['target'], string> = {
	request: 'Request',
	factory: 'Factory',
	people: 'People'
};

export interface AdviceGroup {
	axis: AdviceAxis;
	label: string;
	items: Advice[];
}

export function adviceGroups(advice: Advice[]): AdviceGroup[] {
	return AXES.map(([axis, label]) => ({
		axis,
		label,
		items: advice.filter((one) => one.axis === axis)
	})).filter((group) => group.items.length > 0);
}

export function targetLabel(advice: Advice): string {
	return [TARGETS[advice.target], advice.subject].filter(Boolean).join(' · ');
}

export function doctorRefusal(runs: UnitRun[]): string {
	return runs.some((run) => run.status !== 'running') ? '' : 'No run has ended yet';
}

export function chosenProvider(providers: DoctorProvider[], picked: string): DoctorProvider | undefined {
	return providers.find((provider) => provider.id === picked) ?? providers[0];
}

export function chosenModel(provider: DoctorProvider | undefined, picked: string | null): string {
	const models = provider?.models ?? [];
	return (models.find((model) => model.id === picked) ?? models[0])?.id ?? '';
}

export function diagnosisTokens(diagnosis: Diagnosis): string {
	const count =
		diagnosis.input_tokens +
		diagnosis.cache_read_tokens +
		diagnosis.cache_write_tokens +
		diagnosis.output_tokens;
	return count ? `${tokensLabel(count)} tokens` : 'Tokens unknown';
}

export function diagnosisPrice(diagnosis: Diagnosis): string {
	return diagnosis.cost_usd === null ? 'Unknown' : `$${diagnosis.cost_usd.toFixed(2)}`;
}

export function examinedBy(diagnosis: Diagnosis): string {
	const provider = diagnosis.provider === 'claude' ? 'Claude' : diagnosis.provider;
	return [provider, diagnosis.model].filter(Boolean).join(' · ');
}

export function examining(diagnoses: Diagnosis[]): boolean {
	return diagnoses.some((diagnosis) => diagnosis.status === 'running');
}

function oneLine(text: string): string {
	return text.replace(/\s+/g, ' ').trim();
}

export function diagnosisReport(diagnoses: Diagnosis[]): string[] {
	const done = diagnoses.filter((diagnosis) => diagnosis.status === 'succeeded');
	if (done.length === 0) return [];
	return [
		'## Doctor',
		...done.flatMap((diagnosis) => [
			`### ${diagnosis.created_at} · ${examinedBy(diagnosis)}`,
			diagnosis.summary,
			...adviceGroups(diagnosis.advice).flatMap((group) =>
				group.items.map((advice) =>
					[
						`- ${group.label} · ${targetLabel(advice)}: ${oneLine(advice.title)}`,
						`  - Because: ${oneLine(advice.evidence)}`,
						`  - Do: ${oneLine(advice.action)}`
					].join('\n')
				)
			)
		])
	];
}
