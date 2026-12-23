<script lang="ts">
	import { onMount, tick } from 'svelte';
	import Terminal from '#lib/components/work/Terminal.svelte';
	import { chosenTerminal, signInNotice } from '#lib/work/terminals';
	import WorkerCommands from '#lib/components/work/WorkerCommands.svelte';
	import WorkerSkills from '#lib/components/skills/WorkerSkills.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import { loadSession, sessionStore } from '#lib/stores/sessions.svelte';
	import {
		failure,
		missingPreview,
		PREVIEW_SANDBOX,
		showPreview,
		showLog,
		showTerminal
	} from '#lib/work/session';

	interface Props {
		unitId: string;
		unitTitle: string;
		projectId: string;
		terminalId: string | null;
	}

	let { unitId, unitTitle, projectId, terminalId }: Props = $props();

	const session = $derived(sessionStore.byUnit[unitId] ?? null);
	const loaded = $derived(unitId in sessionStore.byUnit);
	const loadError = $derived(sessionStore.loadErrors[unitId] ?? null);
	const refreshError = $derived(sessionStore.refreshErrors[unitId] ?? null);

	let logElement = $state<HTMLElement | null>(null);

	const bench = $derived(sessionStore.terminals[unitId] ?? null);
	const terminalError = $derived(sessionStore.terminalErrors[unitId] ?? null);
	const current = $derived(bench ? chosenTerminal(bench.terminals, terminalId) : null);
	const notice = $derived(bench && current ? signInNotice(bench.kinds, current.kind) : null);

	const failedStep = $derived(failure(session));
	const missing = $derived(missingPreview(session));

	$effect(() => {
		session?.log;
		void tick().then(() => {
			if (logElement) logElement.scrollTop = logElement.scrollHeight;
		});
	});

	function load() {
		return loadSession(unitId);
	}

	onMount(() => {
		if (!loaded) void load();
	});
</script>

<section class="session" aria-label="Session">
	{#if loadError}
		<LoadError message={loadError} onaction={load} />
	{:else if !loaded}
		<p class="session__note">Loading</p>
	{:else}
		<header class="session__bar">
			<WorkerCommands {unitId} {projectId} />
			<div class="session__end">
				{#if session && showPreview(session)}
					<a class="btn-ghost session__open" href={session.preview_url} target="_blank" rel="noopener">
						Open in a tab
					</a>
				{/if}
				<WorkerSkills {unitId} title={unitTitle} />
			</div>
		</header>

		{#if refreshError}
			<div class="session__failed" role="alert">{refreshError}. Retrying.</div>
		{/if}

		{#if failedStep}
			<div class="session__failed" role="alert">
				{#if failedStep.step}<strong>{failedStep.step} failed</strong>{/if}
				{#if failedStep.reason}<pre>{failedStep.reason}</pre>{/if}
			</div>
		{/if}

		{#if showLog(session, refreshError)}
			<pre class="session__log" aria-label="Log" bind:this={logElement}>{session?.log ?? ''}</pre>
		{/if}

		{#if missing}
			<div class="session__notice" role="status">{missing}</div>
		{/if}

		{#if session && showTerminal(session) && notice}
			<div class="session__notice" role="status">{notice}</div>
		{/if}

		{#if session && showTerminal(session)}
			<div class="session__work">
				{#if current}
					{#key current.id}
						<Terminal sessionId={session.id} terminalId={current.id} />
					{/key}
				{:else if terminalError}
					<div class="session__failed" role="alert">{terminalError}. Retrying.</div>
				{:else}
					<p class="session__note">Opening terminal</p>
				{/if}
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
		flex-shrink: 0;
		min-width: 0;
		min-height: 70vh;

		@include lg {
			flex-shrink: 1;
			min-height: 0;
			border-right: 1px solid $neutral-200;
			overflow-y: auto;
		}

		&__note {
			padding: $space-4;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__bar {
			display: flex;
			flex-wrap: wrap;
			align-items: flex-start;
			gap: $space-2;
			padding: $space-3 $space-4;
		}

		&__end {
			display: flex;
			align-items: center;
			gap: $space-2;
			margin-left: auto;
		}

		&__open {
			padding: $space-1 $space-3;
			text-decoration: none;
			white-space: nowrap;
		}

		&__notice {
			padding: $space-2 $space-4;
			font-size: $text-sm;
			color: $warning-700;
			background: $warning-50;
			border-bottom: 1px solid $warning-100;
		}

		&__failed {
			display: flex;
			flex-direction: column;
			gap: $space-1;
			margin: 0 $space-4 $space-4;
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

		&__log {
			flex: 1;
			min-height: 16rem;
			margin: 0;
			padding: $space-3;
			overflow: auto;
			font-family: $font-mono;
			font-size: $text-xs;
			line-height: $leading-normal;
			color: $neutral-100;
			white-space: pre-wrap;
			word-break: break-word;
			background: $neutral-900;
		}

		&__work {
			display: flex;
			flex: 1;
			flex-direction: column;
			min-height: 0;

			@include lg {
				flex-direction: row;

				> * { flex: 1; min-width: 0; }
			}
		}

		&__preview {
			min-height: 16rem;
			background: $neutral-0;
			border: 0;
			border-top: 1px solid $neutral-200;

			@include lg {
				border-top: 0;
				border-left: 1px solid $neutral-200;
			}
		}
	}
</style>
