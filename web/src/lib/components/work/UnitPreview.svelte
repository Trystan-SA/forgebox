<script lang="ts">
	import { onMount, tick } from 'svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import Spinner from '#lib/components/Spinner.svelte';
	import { loadSession, sessionStore, startPreview, stopSession } from '#lib/stores/sessions.svelte';
	import { failure, isActive, isStarting, missingPreview, PREVIEW_SANDBOX, previewOf, showLog, showPreview } from '#lib/work/session';

	let { unitId }: { unitId: string } = $props();

	const session = $derived(previewOf(sessionStore.byUnit[unitId] ?? null));
	const loadError = $derived(sessionStore.loadErrors[unitId] ?? null);
	const refreshError = $derived(sessionStore.refreshErrors[unitId] ?? null);
	const busy = $derived(sessionStore.busy[unitId] ?? false);
	const failed = $derived(failure(session));
	const missing = $derived(missingPreview(session));

	let logElement = $state<HTMLElement | null>(null);

	$effect(() => {
		session?.log;
		void tick().then(() => {
			if (logElement) logElement.scrollTop = logElement.scrollHeight;
		});
	});

	onMount(() => void loadSession(unitId));
</script>

<section class="preview" aria-label="Preview">
	<div class="preview__bar">
		{#if session && isActive(session)}
			<h2 class="preview__title">Preview</h2>
			{#if isStarting(session)}<Spinner size="sm" />{/if}
			{#if showPreview(session)}
				<a class="btn-ghost preview__open" href={session.preview_url} target="_blank" rel="noopener">Open in a tab</a>
			{/if}
			<button type="button" class="btn-secondary" title="Stop the preview and destroy its sandbox" disabled={busy} onclick={() => stopSession(unitId)}>Stop preview</button>
		{:else}
			<button type="button" class="btn-secondary" title="Run the project with the changes of this request" disabled={busy} onclick={() => startPreview(unitId)}>
				{failed ? 'Preview again' : 'Preview'}
			</button>
		{/if}
	</div>

	{#if loadError}
		<LoadError message={loadError} onaction={() => loadSession(unitId)} />
	{/if}
	{#if refreshError}
		<p class="preview__failed" role="alert">{refreshError}. Retrying.</p>
	{/if}
	{#if failed}
		<p class="preview__failed" role="alert">{failed.step ? `${failed.step} failed: ` : ''}{failed.reason}</p>
	{/if}
	{#if missing}
		<p class="preview__missing" role="status">{missing}</p>
	{/if}
	{#if session && showLog(session, refreshError)}
		<pre class="preview__log" aria-label="Log" bind:this={logElement}>{session.log}</pre>
	{/if}
	{#if session && showPreview(session)}
		<iframe class="preview__frame" title="Preview" sandbox={PREVIEW_SANDBOX} src={session.preview_url}></iframe>
	{/if}
</section>

<style lang="scss">
	.preview {
		display: flex;
		flex: none;
		flex-direction: column;
		gap: $space-2;

		&__bar {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: $space-2;
		}

		&__title {
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
		}

		&__open {
			margin-left: auto;
			text-decoration: none;
		}

		&__failed,
		&__missing {
			padding: $space-3;
			font-size: $text-sm;
			white-space: pre-wrap;
			overflow-wrap: anywhere;
			border-radius: $radius-lg;
		}

		&__failed {
			max-height: 12rem;
			overflow-y: auto;
			color: $error-700;
			background: $error-50;
			border: 1px solid $error-100;
		}

		&__missing {
			color: $warning-700;
			background: $warning-50;
			border: 1px solid $warning-100;
		}

		&__log {
			height: 14rem;
			margin: 0;
			padding: $space-3;
			overflow: auto;
			font-family: $font-mono;
			font-size: $text-xs;
			color: $neutral-100;
			white-space: pre-wrap;
			background: $neutral-900;
			border-radius: $radius-lg;
		}

		&__frame {
			width: 100%;
			height: 70vh;
			background: $neutral-0;
			border: 1px solid $neutral-200;
			border-radius: $radius-lg;
		}
	}
</style>
