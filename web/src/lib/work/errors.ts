import { ApiError } from '#lib/api/error';

export function errorTitle(status: number): string {
	if (status === 404) return 'Page not found';
	if (status === 403) return 'Not allowed';
	return 'Something went wrong';
}

const NETWORK_FAILURES = new Set([
	'Failed to fetch',
	'NetworkError when attempting to fetch resource.',
	'Load failed',
	'fetch failed'
]);

const UNKNOWN = 'unknown error';
const MAX_REASON = 200;

function statusReason(status: number): string {
	if (status === 400) return 'request refused';
	if (status === 401) return 'not signed in';
	if (status === 403) return 'not allowed';
	if (status === 404) return 'not found';
	if (status === 408 || status === 504) return 'the server took too long';
	if (status === 413) return 'too large';
	if (status === 429) return 'too many requests';
	if (status >= 500) return `server error (${status})`;
	return `request refused (${status})`;
}

function cut(text: string): string {
	return text.length > MAX_REASON ? `${text.slice(0, MAX_REASON)}…` : text;
}

function objectReason(value: object): string {
	const message = (value as { message?: unknown }).message;
	if (typeof message === 'string' && message.trim() !== '') return message;
	const json = JSON.stringify(value);
	return json === undefined || json === '{}' ? UNKNOWN : cut(json);
}

export function describeError(err: unknown): string {
	if (err instanceof ApiError) return err.serverMessage ?? statusReason(err.status);
	if (err instanceof TypeError && NETWORK_FAILURES.has(err.message)) return 'cannot reach the server';
	if (err instanceof Error) return err.message.trim() === '' ? UNKNOWN : err.message;
	if (typeof err === 'string') return err.trim() === '' ? UNKNOWN : err;
	if (typeof err === 'object' && err !== null) return objectReason(err);
	if (err === null || err === undefined) return UNKNOWN;
	return String(err);
}

export function failureMessage(what: string, err: unknown): string {
	return `${what}: ${describeError(err)}`;
}

export interface FailureStreak {
	failures: number;
}

export const NO_STREAK: FailureStreak = { failures: 0 };

export function extendStreak(streak: FailureStreak): { streak: FailureStreak; toast: boolean } {
	return { streak: { failures: streak.failures + 1 }, toast: streak.failures === 0 };
}
