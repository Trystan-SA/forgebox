export class ApiError extends Error {
	readonly request: string;
	readonly status: number;
	readonly serverMessage: string | null;

	constructor(request: string, status: number, serverMessage: string | null) {
		super(serverMessage ?? `${request} answered ${status}`);
		this.name = 'ApiError';
		this.request = request;
		this.status = status;
		this.serverMessage = serverMessage;
	}
}

export function describeRequest(path: string, method?: string): string {
	return `${(method ?? 'GET').toUpperCase()} ${path}`;
}

export function serverMessage(body: string): string | null {
	let parsed: unknown;
	try {
		parsed = JSON.parse(body);
	} catch {
		return null;
	}
	if (typeof parsed !== 'object' || parsed === null) return null;
	const error = (parsed as { error?: unknown }).error;
	if (typeof error !== 'string') return null;
	const trimmed = error.trim();
	return trimmed === '' ? null : trimmed;
}
