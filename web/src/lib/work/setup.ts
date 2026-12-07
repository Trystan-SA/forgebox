import { failureMessage } from '#lib/work/errors';

export type SetupStep = 'password' | 'account';

export interface SetupFlow {
	step: SetupStep;
	error: string | null;
}

export const FIRST_STEP: SetupFlow = { step: 'password', error: null };

export async function verifyStep(
	flow: SetupFlow,
	setupPassword: string,
	verify: (setupPassword: string) => Promise<void>
): Promise<SetupFlow> {
	if (setupPassword === '') return flow;
	try {
		await verify(setupPassword);
		return { step: 'account', error: null };
	} catch (err) {
		return { step: 'password', error: failureMessage('Cannot continue', err) };
	}
}

export function backStep(): SetupFlow {
	return FIRST_STEP;
}

export function accountFailure(flow: SetupFlow, err: unknown): SetupFlow {
	return { ...flow, error: failureMessage('Setup not finished', err) };
}
