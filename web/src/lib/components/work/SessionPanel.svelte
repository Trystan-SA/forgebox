<script lang="ts">
	import { onMount } from 'svelte';
	import type { WorkbenchSession } from '#lib/api/types';
	import { getWorkbenchSession, startWorkbenchSession, stopWorkbenchSession } from '#lib/api/client';
	import Terminal from '#lib/components/work/Terminal.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { extendStreak, failureMessage, NO_STREAK } from '#lib/work/errors';
	import {
		canStart,
		canStop,
		failure,
		isStarting,
		PREVIEW_SANDBOX,
		pollDelay,
		showPreview,
		showTerminal,
		stepStatuses
	} from '#lib/work/session';

	interface Props {
		unitId: string;
	}

	let { unitId }: Props = $props();

	let session = $state<WorkbenchSession | null>(null);
	let loading = $state(true);
	let busy = $state(false);
	let retry = $state(0);
	let streak = NO_STREAK;
	let loadError = $state<string | null>(null);
	let refreshError = $state<string | null>(null);

	const steps = $derived(stepStatuses(session));
	const failedStep = $derived(failure(session));

	async function load() {
		loading = true;
		loadError = null;
		try {
			session = await getWorkbenchSession(unitId);
		} catch (err) {
			loadError = failureMessage('Session not loaded', err);
		} finally {
			loading = false;
		}
	}

	onMount(load);

	$effect(() => {
		retry;
		const delay = pollDelay(session);
		if (delay === null) return;
		const timer = setTimeout(async () => {
			try {
				session = await getWorkbenchSession(unitId);
				streak = NO_STREAK;
				refreshError = null;
			} catch (err) {
				refreshError = failureMessage('Session not refreshed', err);
				const next = extendStreak(streak);
				streak = next.streak;
				if (next.toast) pushToast(refreshError, 'error', 5000);
				retry += 1;
			}
		}, delay);
		return () => clearTimeout(timer);
	});

	async function start() {
		busy = true;
		try {
			session = await startWorkbenchSession(unitId);
		} catch (err) {
			pushToast(failureMessage('Not started', err), 'error', 5000);
		} finally {
			busy = false;
		}
	}

	async function stop() {
		busy = true;
		try {
			session = await stopWorkbenchSession(unitId);
		} catch (err) {
			pushToast(failureMessage('Not stopped', err), 'error', 5000);
		} finally {
			busy = false;
		}
	}
</script>

<section class="session" aria-label="Session">
	{#if loading}
		<p class="session__note">Loading</p>
	{:else if loadError}
		<LoadError message={loadError} onaction={load} />
	{:else}
		<header class="session__bar">
			{#if canStart(session)}
				<button type="button" class="btn-primary" onclick={start} disabled={busy}>Start</button>
			{/if}
			{#if canStop(session)}
				<button type="button" class="btn-secondary" onclick={stop} disabled={busy}>Stop</button>
			{/if}
			{#if session && showPreview(session)}
				<a class="btn-ghost session__open" href={session.preview_url} target="_blank" rel="noopener">
					Open in a tab
				</a>
			{/if}
		</header>

		{#if refreshError}
			<p class="session__refresh-error" role="status">{refreshError}. Retrying.</p>
		{/if}

		{#if failedStep}
			<div class="session__failed" role="alert">
				{#if failedStep.step}<strong>{failedStep.step} failed</strong>{/if}
				{#if failedStep.reason}<pre>{failedStep.reason}</pre>{/if}
			</div>
		{/if}

		{#if isStarting(session)}
			<ol class="session__steps" aria-label="Steps">
				{#each steps as row (row.step)}
					<li
						class="session__step session__step--{row.status}"
						aria-current={row.status === 'running' ? 'step' : undefined}
					>
						{row.label}
					</li>
				{/each}
			</ol>
		{/if}

		{#if session && showTerminal(session)}
			<div class="session__work">
				{#key session.id}
					<Terminal sessionId={session.id} />
				{/key}
				{#if showPreview(session)}
					<iframe
						class="session__preview"
						title="Preview"
						sandbox={PREVIEW_SANDBOX}
						src={session.preview_url}
					></iframe>
				{/if}
			</div>
		{/if}
	{/if}
</section>

<style lang="scss">
	.session {
		display: flex;
		flex-direction: column;
		gap: $space-4;
		min-width: 0;
		min-height: 0;
		padding: $space-4;

		@include lg {
			border-right: 1px solid $neutral-200;
			overflow-y: auto;
		}

		&__note {
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__bar {
			display: flex;
			align-items: center;
			gap: $space-2;
		}

		&__open {
			margin-left: auto;
			text-decoration: none;
		}

		&__refresh-error {
			font-size: $text-xs;
			color: $error-700;
		}

		&__failed {
			display: flex;
			flex-direction: column;
			gap: $space-1;
			padding: $space-3;
			font-size: $text-sm;
			color: $error-700;
			background: $error-50;
			border: 1px solid $error-100;
			border-radius: $radius-lg;

			strong { font-weight: $font-semibold; }

			pre {
				margin: 0;
				font-family: $font-mono;
				font-size: $text-xs;
				white-space: pre-wrap;
				word-break: break-word;
			}
		}

		&__steps {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			margin: 0;
			padding: 0;
			list-style: none;
		}

		&__step {
			font-size: $text-sm;
			color: $neutral-500;

			&--done { color: $neutral-700; }

			&--done::after { content: ' done'; }

			&--running {
				font-weight: $font-semibold;
				color: $primary-700;
			}

			&--running::after { content: ' running'; }
		}

		&__work {
			display: flex;
			flex: 1;
			flex-direction: column;
			gap: $space-4;
			min-height: 0;

			@include lg {
				flex-direction: row;

				> * { flex: 1; min-width: 0; }
			}
		}

		&__preview {
			min-height: 16rem;
			background: $neutral-0;
			border: 1px solid $neutral-200;
			border-radius: $radius-lg;
		}
	}
</style>
