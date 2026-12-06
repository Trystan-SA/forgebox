import { describe, it, expect } from 'vitest';
import { accountName } from './account';

describe('accountName', () => {
	it.each([
		['the name', { name: 'Trystan', email: 'trystan@example.com' }, 'Trystan'],
		['the email before the @ when the name is empty', { name: '', email: 'trystan@example.com' }, 'trystan'],
		['the whole email when it has no @', { name: '', email: 'trystan' }, 'trystan']
	])('is %s', (_case, user, expected) => {
		expect(accountName(user)).toBe(expected);
	});
});
