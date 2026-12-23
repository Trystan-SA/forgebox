import {
	deleteUnit,
	closeWorkbenchTerminal,
	getWorkbenchSession,
	listWorkbenchTerminals,
	openWorkbenchTerminal,
	runWorkbenchCommand,
	startWorkbenchPreview,
	startWorkbenchSession,
	stopWorkbenchSession
} from '#lib/api/client';
import type {
	WorkbenchSession,
	WorkbenchTerminal,
	WorkbenchTerminalKind,
	WorkbenchTerminals
} from '#lib/api/types';
import { pushToast } from '#lib/stores/toasts.svelte';
import { extendStreak, failureMessage, NO_STREAK, type FailureStreak } from '#lib/work/errors';
import { hasTerminals, isReady, pollDelay } from '#lib/work/session';
import { defaultKind, needsDefault, sessionChanged, terminalsPollDelay } from '#lib/work/terminals';

type State = {
	byUnit: Record<string, WorkbenchSession | null>;
	loadErrors: Record<string, string | null>;
	refreshErrors: Record<string, string | null>;
	busy: Record<string, boolean>;
	terminals: Record<string, WorkbenchTerminals>;
	terminalErrors: Record<string, string | null>;
};

export const sessionStore = $state<State>({
	byUnit: {},
	loadErrors: {},
	refreshErrors: {},
	busy: {},
	terminals: {},
	terminalErrors: {}
});

const timers = new Map<string, ReturnType<typeof setTimeout>>();
const streaks = new Map<string, FailureStreak>();

function schedule(unitId: string) {
	const delay = pollDelay(sessionStore.byUnit[unitId] ?? null);
	const pending = timers.get(unitId);
	if (pending !== undefined) clearTimeout(pending);
	timers.delete(unitId);
	if (delay === null) return;
	timers.set(
		unitId,
		setTimeout(async () => {
			timers.delete(unitId);
			try {
				const session = await getWorkbenchSession(unitId);
				streaks.set(unitId, NO_STREAK);
				sessionStore.refreshErrors[unitId] = null;
				put(unitId, session);
			} catch (err) {
				const message = failureMessage('Session not refreshed', err);
				sessionStore.refreshErrors[unitId] = message;
				const next = extendStreak(streaks.get(unitId) ?? NO_STREAK);
				streaks.set(unitId, next.streak);
				if (next.toast) pushToast(message, 'error', 5000);
				schedule(unitId);
			}
		}, delay)
	);
}

const terminalTimers = new Map<string, ReturnType<typeof setTimeout>>();
const opening = new Set<string>();

async function refreshTerminals(unitId: string): Promise<void> {
	try {
		const list = await listWorkbenchTerminals(unitId);
		sessionStore.terminals[unitId] = list;
		sessionStore.terminalErrors[unitId] = null;
		if (needsDefault(list.terminals) && !opening.has(unitId)) {
			opening.add(unitId);
			try {
				await openWorkbenchTerminal(unitId, defaultKind(list.kinds));
				sessionStore.terminals[unitId] = await listWorkbenchTerminals(unitId);
			} finally {
				opening.delete(unitId);
			}
		}
	} catch (err) {
		if (sessionChanged(err)) {
			await loadSession(unitId);
			if (!isReady(sessionStore.byUnit[unitId] ?? null)) {
				sessionStore.terminalErrors[unitId] = null;
				return;
			}
		}
		sessionStore.terminalErrors[unitId] = failureMessage('Terminals not loaded', err);
	}
}

function scheduleTerminals(unitId: string, immediately: boolean) {
	const pending = terminalTimers.get(unitId);
	if (pending !== undefined) clearTimeout(pending);
	terminalTimers.delete(unitId);
	const ready = hasTerminals(sessionStore.byUnit[unitId] ?? null);
	if (!ready) {
		delete sessionStore.terminals[unitId];
		return;
	}
	const delay = immediately ? 0 : terminalsPollDelay(ready);
	if (delay === null) return;
	terminalTimers.set(
		unitId,
		setTimeout(async () => {
			terminalTimers.delete(unitId);
			await refreshTerminals(unitId);
			scheduleTerminals(unitId, false);
		}, delay)
	);
}

function put(unitId: string, session: WorkbenchSession | null) {
	const wasReady = hasTerminals(sessionStore.byUnit[unitId] ?? null);
	sessionStore.byUnit[unitId] = session;
	schedule(unitId);
	if (hasTerminals(session) !== wasReady || (hasTerminals(session) && !terminalTimers.has(unitId))) {
		scheduleTerminals(unitId, true);
	}
}

export async function loadSession(unitId: string): Promise<void> {
	sessionStore.loadErrors[unitId] = null;
	try {
		put(unitId, await getWorkbenchSession(unitId));
	} catch (err) {
		sessionStore.loadErrors[unitId] = failureMessage('Session not loaded', err);
	}
}

async function act(
	unitId: string,
	run: (unitId: string) => Promise<WorkbenchSession>,
	failed: string
): Promise<void> {
	sessionStore.busy[unitId] = true;
	try {
		put(unitId, await run(unitId));
	} catch (err) {
		pushToast(failureMessage(failed, err), 'error', 5000);
	} finally {
		sessionStore.busy[unitId] = false;
	}
}

export function startSession(unitId: string): Promise<void> {
	return act(unitId, (id) => startWorkbenchSession(id), 'Not started');
}

export function startPreview(unitId: string): Promise<void> {
	return act(unitId, startWorkbenchPreview, 'Preview not started');
}

export function stopSession(unitId: string): Promise<void> {
	return act(unitId, stopWorkbenchSession, 'Not stopped');
}

export async function addTerminal(unitId: string, kind: WorkbenchTerminalKind): Promise<void> {
	try {
		await openWorkbenchTerminal(unitId, kind);
		await refreshTerminals(unitId);
	} catch (err) {
		pushToast(failureMessage('Terminal not opened', err), 'error', 5000);
	}
}

export async function runCommand(unitId: string, commandId: string): Promise<WorkbenchTerminal> {
	const terminal = await runWorkbenchCommand(unitId, commandId);
	await refreshTerminals(unitId);
	return terminal;
}

export async function removeTerminal(unitId: string, terminalId: string): Promise<void> {
	try {
		await closeWorkbenchTerminal(unitId, terminalId);
		await refreshTerminals(unitId);
	} catch (err) {
		pushToast(failureMessage('Terminal not closed', err), 'error', 5000);
	}
}

export async function removeWorker(unitId: string): Promise<boolean> {
	sessionStore.busy[unitId] = true;
	try {
		await deleteUnit(unitId);
	} catch (err) {
		pushToast(failureMessage('Worker not deleted', err), 'error', 5000);
		return false;
	} finally {
		sessionStore.busy[unitId] = false;
	}
	forgetUnit(unitId);
	return true;
}

function forgetUnit(unitId: string): void {
	for (const timer of [timers, terminalTimers]) {
		const pending = timer.get(unitId);
		if (pending !== undefined) clearTimeout(pending);
		timer.delete(unitId);
	}
	streaks.delete(unitId);
	delete sessionStore.byUnit[unitId];
	delete sessionStore.loadErrors[unitId];
	delete sessionStore.refreshErrors[unitId];
	delete sessionStore.busy[unitId];
	delete sessionStore.terminals[unitId];
	delete sessionStore.terminalErrors[unitId];
}

export function forgetSessions(): void {
	for (const timer of timers.values()) clearTimeout(timer);
	timers.clear();
	for (const timer of terminalTimers.values()) clearTimeout(timer);
	terminalTimers.clear();
	streaks.clear();
}
