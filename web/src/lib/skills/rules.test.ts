import { describe, expect, it } from 'vitest';
import {
	fieldOfRefusal,
	trimmed,
	validateDescription,
	validateDraft,
	validateInstructions,
	validateName
} from './rules';

describe('validateName', () => {
	it.each<[string, boolean]>([
		['pr-review', true],
		['a', true],
		['a1-b2-c3', true],
		['x'.repeat(64), true],
		['x'.repeat(65), false],
		['', false],
		['-a', false],
		['a-', false],
		['a--b', false],
		['Upper', false],
		['has space', false],
		['under_score', false],
		['é', false]
	])('%j is valid: %s', (name, valid) => {
		expect(validateName(name) === null).toBe(valid);
	});

	it.each<[string, string]>([
		['', 'Enter a name.'],
		['x'.repeat(65), 'At most 64 characters.']
	])('explains %j', (name, message) => {
		expect(validateName(name)).toBe(message);
	});
});

describe('validateDescription and validateInstructions', () => {
	it.each<[string, string, boolean]>([
		['description', 'Review a change.', true],
		['description', '   ', false],
		['description', '', false],
		['description', 'x'.repeat(1024), true],
		['description', 'x'.repeat(1025), false],
		['description', `  ${'x'.repeat(1024)}  `, true],
		['instructions', '1. Read.', true],
		['instructions', '\n \n', false],
		['instructions', 'x'.repeat(20000), true],
		['instructions', 'x'.repeat(20001), false]
	])('%s %j is valid: %s', (kind, value, valid) => {
		const result = kind === 'description' ? validateDescription(value) : validateInstructions(value);
		expect(result === null).toBe(valid);
	});
});

describe('validateDraft', () => {
	it('is empty for a valid draft', () => {
		expect(validateDraft({ name: 'a', description: 'd', instructions: 'i' })).toEqual({});
	});

	it('names every failing field', () => {
		expect(Object.keys(validateDraft({ name: '', description: ' ', instructions: '' }))).toEqual([
			'name',
			'description',
			'instructions'
		]);
	});
});

describe('trimmed', () => {
	it('trims description and instructions only', () => {
		expect(trimmed({ name: 'a', description: ' d ', instructions: '\ni\n' })).toEqual({
			name: 'a',
			description: 'd',
			instructions: 'i'
		});
	});
});

describe('fieldOfRefusal', () => {
	it.each<[number, string | null, string | null]>([
		[409, 'skill name already used', 'name'],
		[409, null, 'name'],
		[400, 'invalid skill name', 'name'],
		[400, 'description is required', 'description'],
		[400, 'instructions are required', 'instructions'],
		[400, 'unknown scope', null],
		[400, null, null],
		[500, 'name', null]
	])('%i %j goes to %j', (status, message, field) => {
		expect(fieldOfRefusal(status, message)).toBe(field);
	});
});
