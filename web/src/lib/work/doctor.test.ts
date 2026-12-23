import { describe, expect, it } from 'vitest';
import type { Advice, Diagnosis, DoctorProvider, UnitRun } from '#lib/api/types';
import {
	adviceGroups,
	chosenModel,
	chosenProvider,
	diagnosisPrice,
	diagnosisReport,
	diagnosisTokens,
	doctorRefusal,
	examinedBy,
	examining,
	targetLabel
} from './doctor';

function advice(patch: Partial<Advice>): Advice {
	return { axis: 'cost', target: 'factory', subject: '', title: 't', evidence: 'e', action: 'a', ...patch };
}

function diagnosis(patch: Partial<Diagnosis>): Diagnosis {
	return {
		id: 'd',
		unit_id: 'u',
		provider: 'claude',
		model: '',
		status: 'succeeded',
		requested_by: 'ana',
		summary: 'Went well',
		advice: [],
		error: '',
		input_tokens: 1,
		cache_read_tokens: 2,
		cache_write_tokens: 3,
		output_tokens: 4,
		cost_usd: null,
		created_at: '2026-12-23T10:00:00Z',
		ended_at: null,
		...patch
	};
}

const providers: DoctorProvider[] = [
	{ id: 'claude', label: 'Claude', models: [{ id: '', label: 'Default' }, { id: 'h', label: 'Haiku' }] },
	{ id: 'OpenAI', label: 'OpenAI', models: [{ id: 'g', label: 'GPT' }] }
];

describe('adviceGroups', () => {
	it('groups by axis in a fixed order and leaves out an empty one', () => {
		const groups = adviceGroups([
			advice({ axis: 'quality', title: 'q' }),
			advice({ axis: 'speed', title: 's1' }),
			advice({ axis: 'speed', title: 's2' })
		]);
		expect(groups.map((g) => [g.label, g.items.map((i) => i.title)])).toEqual([
			['Speed', ['s1', 's2']],
			['Quality', ['q']]
		]);
	});

	it('names the human intervention axis in words', () => {
		expect(adviceGroups([advice({ axis: 'human_intervention' })])[0].label).toBe('Human intervention');
	});
});

describe('targetLabel', () => {
	it.each([
		['request', '', 'Request'],
		['factory', 'Coder', 'Factory · Coder'],
		['people', '', 'People']
	] as const)('writes %s %j', (target, subject, label) => {
		expect(targetLabel(advice({ target, subject }))).toBe(label);
	});
});

describe('doctorRefusal', () => {
	it.each([
		['no run', [], 'No run has ended yet'],
		['a run still going', ['running'], 'No run has ended yet'],
		['a failed run', ['failed'], ''],
		['a new run after one', ['succeeded', 'running'], '']
	])('with %s', (_, statuses, refusal) => {
		expect(doctorRefusal(statuses.map((status) => ({ status }) as UnitRun))).toBe(refusal);
	});
});

describe('the choice of provider and model', () => {
	it.each([
		['', 'claude'],
		['OpenAI', 'OpenAI'],
		['Gone', 'claude']
	])('picked %j gives %s', (picked, id) => {
		expect(chosenProvider(providers, picked)?.id).toBe(id);
	});

	it('has none without providers', () => {
		expect(chosenProvider([], '')).toBeUndefined();
	});

	it.each([
		[0, null, ''],
		[0, 'h', 'h'],
		[0, 'g', ''],
		[1, null, 'g']
	])('offers on provider %i, picked %j, the model %j', (at, picked, model) => {
		expect(chosenModel(providers[at], picked)).toBe(model);
	});
});

describe('the figures of a diagnosis', () => {
	it.each([
		[{}, '10 tokens'],
		[{ input_tokens: 0, cache_read_tokens: 0, cache_write_tokens: 0, output_tokens: 0 }, 'Tokens unknown']
	])('writes the tokens of %j as %s', (patch, label) => {
		expect(diagnosisTokens(diagnosis(patch))).toBe(label);
	});

	it.each([
		[null, 'Unknown'],
		[0.254, '$0.25']
	])('writes the price %j', (cost_usd, label) => {
		expect(diagnosisPrice(diagnosis({ cost_usd }))).toBe(label);
	});

	it.each([
		['claude', '', 'Claude'],
		['claude', 'h', 'Claude · h'],
		['OpenAI', 'g', 'OpenAI · g']
	])('says %s %j examined', (provider, model, label) => {
		expect(examinedBy(diagnosis({ provider, model }))).toBe(label);
	});

	it.each([
		[['running'], true],
		[['failed', 'succeeded'], false],
		[[], false]
	] as const)('knows %j is examining: %s', (statuses, is) => {
		expect(examining(statuses.map((status) => diagnosis({ status })))).toBe(is);
	});
});

describe('diagnosisReport', () => {
	it('writes the succeeded diagnoses with their advice', () => {
		const report = diagnosisReport([
			diagnosis({ advice: [advice({ title: 'Use Haiku', subject: 'Coder' })] }),
			diagnosis({ status: 'failed', summary: '', error: 'boom' })
		]).join('\n\n');
		expect(report).toContain('## Doctor');
		expect(report).toContain('Went well');
		expect(report).toContain('- Cost · Factory · Coder: Use Haiku');
		expect(report).toContain('  - Because: e');
		expect(report).toContain('  - Do: a');
		expect(report).not.toContain('boom');
	});

	it('writes nothing without a succeeded diagnosis', () => {
		expect(diagnosisReport([diagnosis({ status: 'running' })])).toEqual([]);
	});
});
