<script lang="ts">
	import { onMount } from 'svelte';
	import { get } from 'svelte/store';
	import type { Terminal } from '@xterm/xterm';
	import type { FitAddon } from '@xterm/addon-fit';
	import { auth } from '#lib/stores/auth';
	import {
		authFrame,
		closeMessage,
		parseServerFrame,
		resizeFrame,
		terminalUrl
	} from '#lib/work/terminal';

	interface Props {
		sessionId: string;
		terminalId: string;
	}

	let { sessionId, terminalId }: Props = $props();

	let host: HTMLDivElement;
	let term: Terminal | null = null;
	let fit: FitAddon | null = null;
	let socket: WebSocket | null = null;
	let authed = false;
	let ended = $state<string | null>(null);
	let problem = $state<string | null>(null);

	function sendSize() {
		if (!term || !socket || !authed || socket.readyState !== WebSocket.OPEN) return;
		socket.send(resizeFrame(term.cols, term.rows));
	}

	function refit() {
		fit?.fit();
		sendSize();
	}

	function connect() {
		if (!term) return;
		ended = null;
		problem = null;
		authed = false;
		const ws = new WebSocket(terminalUrl(window.location, sessionId, terminalId));
		ws.binaryType = 'arraybuffer';
		socket = ws;
		let exited = false;

		ws.onopen = () => ws.send(authFrame(get(auth).token ?? ''));
		ws.onmessage = (event) => {
			if (typeof event.data === 'string') {
				const frame = parseServerFrame(event.data);
				if (frame.type === 'auth_ok') {
					authed = true;
					term?.focus();
					sendSize();
				} else if (frame.type === 'exit') {
					exited = true;
					ended = `Agent exited (${frame.code}).`;
				} else {
					console.error('terminal frame unreadable', event.data, frame.reason);
					problem = `Terminal message not read: ${frame.reason}`;
				}
				return;
			}
			term?.write(new Uint8Array(event.data as ArrayBuffer));
		};
		ws.onclose = (event) => {
			if (socket !== ws) return;
			authed = false;
			if (!exited) ended = closeMessage(event.code);
		};
	}

	onMount(() => {
		let disposed = false;
		let observer: ResizeObserver | null = null;

		(async () => {
			const [{ Terminal }, { FitAddon }] = await Promise.all([
				import('@xterm/xterm'),
				import('@xterm/addon-fit'),
				import('@xterm/xterm/css/xterm.css')
			]);
			if (disposed) return;
			term = new Terminal({
				fontFamily: '"JetBrains Mono", monospace',
				fontSize: 13,
				cursorBlink: true,
				theme: { background: '#111827', foreground: '#f3f4f6' }
			});
			fit = new FitAddon();
			term.loadAddon(fit);
			term.open(host);
			term.onData((data) => {
				if (authed && socket?.readyState === WebSocket.OPEN) {
					socket.send(new TextEncoder().encode(data));
				}
			});
			term.onResize(sendSize);
			observer = new ResizeObserver(refit);
			observer.observe(host);
			fit.fit();
			connect();
		})();

		window.addEventListener('resize', refit);

		return () => {
			disposed = true;
			window.removeEventListener('resize', refit);
			observer?.disconnect();
			const ws = socket;
			socket = null;
			ws?.close();
			term?.dispose();
		};
	});
</script>

<div class="terminal">
	<div class="terminal__screen" bind:this={host}></div>
	{#if problem && !ended}
		<div class="terminal__ended terminal__ended--problem" role="alert">
			<span>{problem}</span>
		</div>
	{/if}
	{#if ended}
		<div class="terminal__ended" role="status">
			<span>{ended}</span>
			<button type="button" class="btn-secondary" onclick={connect}>Reconnect</button>
		</div>
	{/if}
</div>

<style lang="scss">
	.terminal {
		display: flex;
		flex-direction: column;
		flex: 1;
		min-height: 16rem;
		background: $neutral-900;
		overflow: hidden;

		&__screen {
			flex: 1;
			min-height: 0;
			padding: $space-2 0 0 $space-2;
		}

		&__ended {
			display: flex;
			align-items: center;
			justify-content: space-between;
			gap: $space-3;
			padding: $space-2 $space-3;
			font-size: $text-sm;
			color: $neutral-100;
			border-top: 1px solid $neutral-700;

			&--problem {
				color: $error-100;
			}
		}
	}
</style>
