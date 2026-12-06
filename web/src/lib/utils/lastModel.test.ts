import { describe, it, expect } from 'vitest';
import { readLastModel } from './lastModel';

describe('readLastModel', () => {
	it.each([
		[null, null],
		['{"provider":"openai","model":"gpt-5"}', { provider: 'openai', model: 'gpt-5' }],
		['{"provider":"openai"}', null],
		['{"provider":1,"model":"gpt-5"}', null],
		['"openai"', null],
		['null', null],
		['not json', null]
	])('%s', (raw, expected) => {
		expect(readLastModel(raw)).toEqual(expected);
	});
});
