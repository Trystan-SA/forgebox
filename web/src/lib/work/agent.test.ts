import { describe, expect, it } from 'vitest';
import type { HarnessInfo } from '#lib/api/types';
import { agentOf, barsOf, modelsOf, ratingText, summaryOf } from './agent';
import { HARNESS_ICONS } from './icons';

const harnesses: HarnessInfo[] = [
	{ id: 'claude_code', label: 'Claude Code', models: [{ id: 'claude-opus-5-5', label: 'Opus 5.5', note: '', cost: 3, intelligence: 3 }] },
	{ id: 'codex', label: 'Codex', models: [] }
];

describe('agentOf', () => {
	it.each([
		['claude_code', 'claude-opus-5-5', { harness: 'claude_code', text: 'Claude Code · Opus 5.5' }],
		['codex', 'gpt-x', { harness: 'codex', text: 'Codex · gpt-x' }],
		['gemini_cli', 'gemini-2.5-pro', { harness: 'gemini_cli', text: 'gemini_cli · gemini-2.5-pro' }],
		['claude_code', '', null],
		[null, 'claude-opus-5-5', null]
	] as const)('%s with model %j gives %j', (harness, model, expected) => {
		expect(agentOf(harnesses, harness, model)).toEqual(expected);
	});

	it.each(Object.keys(HARNESS_ICONS))('draws the mark of %s', (key) => {
		expect(HARNESS_ICONS[key as keyof typeof HARNESS_ICONS]).toMatch(/^[Mm]/);
	});

	it('gives each harness its own drawing', () => {
		expect(new Set(Object.values(HARNESS_ICONS)).size).toBe(3);
	});
});

describe('summaryOf and modelsOf', () => {
	it.each([
		['claude_code', 'claude-opus-5-5', 'Claude Code · Opus 5.5'],
		['claude_code', '', 'Claude Code · Default'],
		['codex', 'gpt-x', 'Codex · gpt-x'],
		[null, '', 'Choose an agent']
	] as const)('%s with %j reads %s', (harness, model, text) => {
		expect(summaryOf(harnesses, harness, model)).toBe(text);
	});

	it('lists the models of a harness, none for an unknown one', () => {
		expect(modelsOf(harnesses, 'claude_code').map((m) => m.id)).toEqual(['claude-opus-5-5']);
		expect(modelsOf(harnesses, 'gemini_cli')).toEqual([]);
		expect(modelsOf(harnesses, null)).toEqual([]);
	});
});

describe('ratings', () => {
	it.each([
		[0, [false, false, false]],
		[1, [true, false, false]],
		[2, [true, true, false]],
		[3, [true, true, true]],
		[9, [true, true, true]],
		[-1, [false, false, false]],
		[1.6, [true, true, false]]
	])('draws %s as %j', (level, bars) => {
		expect(barsOf(level)).toEqual(bars);
	});

	it('says both ratings in words', () => {
		expect(ratingText({ cost: 1, intelligence: 3 })).toBe('Intelligence 3 of 3, cost 1 of 3');
	});
});
