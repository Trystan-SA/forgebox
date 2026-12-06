export const CLOSE_NORMAL = 1000;
export const CLOSE_GOING_AWAY = 1001;
export const CLOSE_ABNORMAL = 1006;
export const CLOSE_AUTH_ERROR = 4001;

export function closeProblem(code: number, reason: string): string {
	if (code === CLOSE_ABNORMAL) return 'server not reachable';
	if (code === CLOSE_GOING_AWAY) return 'server restarting';
	if (code === CLOSE_AUTH_ERROR) return 'not signed in';
	if (code === CLOSE_NORMAL) return 'closed by the server';
	return reason.trim() === '' ? `closed (${code})` : reason;
}

export function connectionLabel(connected: boolean, problem: string | null): string {
	if (connected) return 'Connected';
	return problem ? `Disconnected: ${problem}` : 'Disconnected';
}
