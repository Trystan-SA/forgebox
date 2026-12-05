import { FIRST_DELAY_MS, nextDelay } from './backoff';

// Wire envelope shared by every server message.
type SocketMessage = {
	type: string;
	payload?: unknown;
};

type Handler = (payload: unknown) => void;

type State = {
	connected: boolean;
};

export const socketStore = $state<State>({ connected: false });

const handlers = new Map<string, Set<Handler>>();
let socket: WebSocket | null = null;
let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
let reconnectDelayMs = FIRST_DELAY_MS;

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

function dispatch(msg: SocketMessage) {
	const set = handlers.get(msg.type);
	if (!set) return;
	for (const h of set) {
		try {
			h(msg.payload);
		} catch (err) {
			console.error('socket handler threw', err);
		}
	}
}

function send(msg: SocketMessage) {
	if (!socket || socket.readyState !== WebSocket.OPEN) return;
	socket.send(JSON.stringify(msg));
}

// sendMessage is the public outbound dispatcher used by chat consumers (e.g.
// approval decisions). Falls through silently when the socket is not yet
// connected — the underlying send() guards on readyState.
export function sendMessage(type: string, payload?: unknown) {
	send({ type, payload });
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
		} catch {
			return;
		}

		switch (msg.type) {
			case 'auth_ok':
				socketStore.connected = true;
				reconnectDelayMs = FIRST_DELAY_MS;
				return;
			case 'auth_error':
				// Bad token — close and let the auth flow re-trigger a connect.
				ws.close();
				return;
			case 'ping':
				send({ type: 'pong' });
				return;
			default:
				dispatch(msg);
		}
	};

	ws.onclose = () => {
		if (socket !== ws) return;
		socketStore.connected = false;
		socket = null;
		scheduleReconnect();
	};

	ws.onerror = () => {
		// onclose will fire next; reconnect logic lives there.
	};
}

// Call after login so a freshly stored token gets picked up immediately
// instead of waiting for the next reconnect tick.
export function reconnect() {
	if (reconnectTimer) {
		clearTimeout(reconnectTimer);
		reconnectTimer = null;
	}
	if (socket) {
		try {
			socket.close();
		} catch {
			// ignore
		}
		socket = null;
	}
	socketStore.connected = false;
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
