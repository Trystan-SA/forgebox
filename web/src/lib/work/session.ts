import type { WorkbenchSession, WorkbenchSessionState, WorkbenchSessionStep } from '#lib/api/types';

export type Step = Exclude<WorkbenchSessionStep, ''>;
export type StepStatus = 'done' | 'running' | 'failed' | 'todo';

export interface StepRow {
	step: Step;
	label: string;
	status: StepStatus;
}

export const POLL_DELAY_MS = 1000;
export const PREVIEW_SANDBOX = 'allow-scripts allow-forms';

const STEPS: { step: Step; label: string }[] = [
	{ step: 'boot', label: 'Boot' },
	{ step: 'clone', label: 'Clone' },
	{ step: 'install', label: 'Install' },
	{ step: 'launch', label: 'Launch' }
];

const STARTING: WorkbenchSessionState[] = ['starting', 'cloning', 'installing', 'launching'];

function index(step: WorkbenchSessionStep): number {
	return STEPS.findIndex((s) => s.step === step);
}

function stepOf(session: WorkbenchSession): number {
	switch (session.state) {
		case 'starting':
			return 0;
		case 'cloning':
			return 1;
		case 'installing':
			return 2;
		case 'launching':
			return 3;
		default:
			return index(session.step);
	}
}

export function stepStatuses(session: WorkbenchSession | null): StepRow[] {
	return STEPS.map(({ step, label }, i) => ({ step, label, status: status(session, i) }));
}

function status(session: WorkbenchSession | null, i: number): StepStatus {
	if (!session) return 'todo';
	if (session.state === 'ready') return 'done';
	if (session.state === 'stopped') return 'todo';
	const at = stepOf(session);
	if (session.state === 'failed') {
		if (at < 0) return 'todo';
		return i < at ? 'done' : i === at ? 'failed' : 'todo';
	}
	return i < at ? 'done' : i === at ? 'running' : 'todo';
}

export function isStarting(session: WorkbenchSession | null): boolean {
	return session !== null && STARTING.includes(session.state);
}

export function isReady(session: WorkbenchSession | null): boolean {
	return session?.state === 'ready';
}

export function isActive(session: WorkbenchSession | null): boolean {
	return isStarting(session) || isReady(session);
}

export function canStart(session: WorkbenchSession | null): boolean {
	return !isActive(session);
}

export function canStop(session: WorkbenchSession | null): boolean {
	return isActive(session);
}

export function showTerminal(session: WorkbenchSession | null): boolean {
	return isReady(session);
}

export function showPreview(session: WorkbenchSession | null): boolean {
	return isReady(session) && session !== null && session.preview_url !== '';
}

export function pollDelay(session: WorkbenchSession | null): number | null {
	return isStarting(session) ? POLL_DELAY_MS : null;
}

export function failure(session: WorkbenchSession | null): { step: string; reason: string } | null {
	if (session?.state !== 'failed') return null;
	const row = STEPS.find((s) => s.step === session.step);
	return { step: row?.label ?? '', reason: session.reason };
}
