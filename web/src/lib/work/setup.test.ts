import { describe, it, expect, vi } from 'vitest';
import { ApiError } from '#lib/api/error';
import { accountFailure, backStep, FIRST_STEP, verifyStep } from './setup';

describe('verifyStep', () => {
	it('moves to the account step when the setup password is accepted', async () => {
		const verify = vi.fn().mockResolvedValue(undefined);
		const flow = await verifyStep({ step: 'password', error: 'old' }, 's3cret', verify);
		expect(flow).toEqual({ step: 'account', error: null });
		expect(verify).toHaveBeenCalledWith('s3cret');
	});

	it('sends the password as typed, spaces included', async () => {
		const verify = vi.fn().mockResolvedValue(undefined);
		await verifyStep(FIRST_STEP, ' s3cret ', verify);
		expect(verify).toHaveBeenCalledWith(' s3cret ');
	});

	it.each([
		['wrong password', new ApiError('POST /setup/verify', 403, 'invalid setup password'), 'Cannot continue: invalid setup password'],
		['locked', new ApiError('POST /setup/verify', 429, 'too many failed setup attempts — try again later'), 'Cannot continue: too many failed setup attempts — try again later'],
		['unreachable', new TypeError('Failed to fetch'), 'Cannot continue: cannot reach the server']
	])('stays on the password step when %s', async (_name, err, message) => {
		const flow = await verifyStep(FIRST_STEP, 'nope', vi.fn().mockRejectedValue(err));
		expect(flow).toEqual({ step: 'password', error: message });
	});

	it('does not call the server for an empty password', async () => {
		const verify = vi.fn();
		const flow = await verifyStep(FIRST_STEP, '', verify);
		expect(flow).toBe(FIRST_STEP);
		expect(verify).not.toHaveBeenCalled();
	});
});

describe('backStep', () => {
	it('returns to the password step and clears the error', () => {
		expect(backStep()).toEqual({ step: 'password', error: null });
	});
});

describe('accountFailure', () => {
	it('keeps the account step and says what failed', () => {
		const flow = accountFailure({ step: 'account', error: null }, new ApiError('POST /setup', 409, 'setup already completed'));
		expect(flow).toEqual({ step: 'account', error: 'Setup not finished: setup already completed' });
	});
});
