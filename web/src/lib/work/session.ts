import type { Unit, UnitRun, WorkbenchSession, WorkbenchSessionState, WorkbenchSessionStep } from '#lib/api/types';

export type Step = Exclude<WorkbenchSessionStep, ''>;

export const POLL_DELAY_MS = 1000;
export const PREVIEW_SANDBOX = 'allow-scripts allow-forms';

const STEPS: { step: Step; label: string }[] = [
	{ step: 'boot', label: 'Boot' },
	{ step: 'clone', label: 'Clone' },
	{ step: 'install', label: 'Install' },
	{ step: 'launch', label: 'Launch' }
];

const STARTING: WorkbenchSessionState[] = ['starting', 'cloning', 'installing', 'launching'];

export function isStarting(session: WorkbenchSession | null): boolean {
	return session !== null && STARTING.includes(session.state);
}

export function showLog(session: WorkbenchSession | null, refreshError: string | null): boolean {
	return isStarting(session) && refreshError === null;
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

export type UnitStatus = 'idle' | 'starting' | 'ready' | 'failed';

export function unitStatus(session: WorkbenchSession | null): UnitStatus {
	if (isStarting(session)) return 'starting';
	if (isReady(session)) return 'ready';
	return session?.state === 'failed' ? 'failed' : 'idle';
}

export function canPreview(unit: Pick<Unit, 'place'>, runs: Pick<UnitRun, 'status'>[]): boolean {
	return unit.place === 'factory' && runs.some((run) => run.status === 'succeeded');
}

export function previewOf(session: WorkbenchSession | null): WorkbenchSession | null {
	return session?.purpose === 'preview' ? session : null;
}

export function hasTerminals(session: WorkbenchSession | null): boolean {
	return isReady(session) && session?.purpose !== 'preview';
}

export function missingPreview(session: WorkbenchSession | null): string {
	if (!isReady(session) || session?.preview_port !== null) return '';
	return 'No preview: ForgeBox found no command and port to run this project. Add run and port to .forgebox.yml.';
}
