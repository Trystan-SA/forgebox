import { FIRST_DELAY_MS, nextDelay } from './backoff';
import { closeProblem } from './connection';
import { pushToast } from './toasts.svelte';
import { describeError, extendStreak, NO_STREAK } from '#lib/work/errors';

type SocketMessage = {
	type: string;
	payload?: unknown;
};

type Handler = (payload: unknown) => void;

type State = {
	connected: boolean;
	problem: string | null;
};

export const socketStore = $state<State>({ connected: false, problem: null });

const handlers = new Map<string, Set<Handler>>();
let socket: WebSocket | null = null;
let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
let reconnectDelayMs = FIRST_DELAY_MS;
let trouble = NO_STREAK;

function getWSUrl(): string {
	const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
	return `${proto}//${window.location.host}/api/v1/ws`;
}

function getToken(): string | null {
	return localStorage.getItem('forgebox_token');
}

export function subscribe(type: string, handler: Handler): () => void {
	let set = handlers.get(type);
	if (!set) {
		set = new Set();
		handlers.set(type, set);
	}
	set.add(handler);
	return () => {
		set?.delete(handler);
	};
}

function liveUpdateFailed(what: string, data: unknown, err: unknown) {
	console.error(what, data, err);
	const next = extendStreak(trouble);
	trouble = next.streak;
	if (next.toast) {
		pushToast(`${what}: ${describeError(err)}. Reload the page to catch up.`, 'error', 8000);
	}
}

function dispatch(msg: SocketMessage): boolean {
	const set = handlers.get(msg.type);
	if (!set) return true;
	let shown = true;
	for (const h of set) {
		try {
			h(msg.payload);
		} catch (err) {
			liveUpdateFailed('Live update not shown', msg, err);
			shown = false;
		}
	}
	return shown;
}

function send(msg: SocketMessage): boolean {
	if (!socket || socket.readyState !== WebSocket.OPEN) return false;
	socket.send(JSON.stringify(msg));
	return true;
}

export function sendMessage(type: string, payload?: unknown): boolean {
	return send({ type, payload });
}

function scheduleReconnect() {
	if (reconnectTimer) return;
	reconnectTimer = setTimeout(() => {
		reconnectTimer = null;
		connect();
	}, reconnectDelayMs);
	reconnectDelayMs = nextDelay(reconnectDelayMs);
}

function retryNow() {
	if (socket && socket.readyState <= WebSocket.OPEN) return;
	if (reconnectTimer) {
		clearTimeout(reconnectTimer);
		reconnectTimer = null;
	}
	reconnectDelayMs = FIRST_DELAY_MS;
	connect();
}

function connect() {
	if (socket && socket.readyState <= WebSocket.OPEN) return;

	const token = getToken();
	if (!token) return;

	const ws = new WebSocket(getWSUrl());
	socket = ws;

	ws.onopen = () => {
		send({ type: 'auth', payload: { token } });
	};

	ws.onmessage = (e) => {
		let msg: SocketMessage;
		try {
			msg = JSON.parse(e.data);
		} catch (err) {
			liveUpdateFailed('Live update not read', e.data, err);
			return;
		}
		if (typeof msg !== 'object' || msg === null || typeof msg.type !== 'string') {
			liveUpdateFailed('Live update not read', e.data, 'not a message');
			return;
		}

		switch (msg.type) {
			case 'auth_ok':
				socketStore.connected = true;
				socketStore.problem = null;
				reconnectDelayMs = FIRST_DELAY_MS;
				return;
			case 'auth_error':
				ws.close();
				return;
			case 'ping':
				send({ type: 'pong' });
				return;
			default:
				if (dispatch(msg)) trouble = NO_STREAK;
		}
	};

	ws.onclose = (e) => {
		if (socket !== ws) return;
		socketStore.connected = false;
		socketStore.problem = closeProblem(e.code, e.reason);
		socket = null;
		scheduleReconnect();
	};
}

export function reconnect() {
	if (reconnectTimer) {
		clearTimeout(reconnectTimer);
		reconnectTimer = null;
	}
	if (socket) {
		socket.close();
		socket = null;
	}
	socketStore.connected = false;
	socketStore.problem = null;
	reconnectDelayMs = FIRST_DELAY_MS;
	connect();
}

if (typeof window !== 'undefined') {
	connect();
	window.addEventListener('focus', retryNow);
	window.addEventListener('online', retryNow);
	document.addEventListener('visibilitychange', () => {
		if (document.visibilityState === 'visible') retryNow();
	});
}
