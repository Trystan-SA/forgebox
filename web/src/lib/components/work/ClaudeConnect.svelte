<script lang="ts">
	import { untrack } from 'svelte';
	import { finishClaudeSignIn, saveClaudeToken, startClaudeSignIn } from '#lib/api/client';
	import { claudeDialog, refreshClaude } from '#lib/stores/claude.svelte';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { canConnect } from '#lib/work/claude';
	import { failureMessage } from '#lib/work/errors';
	import Spinner from '#lib/components/Spinner.svelte';

	let pasting = $state(false);
	let value = $state('');
	let url = $state('');
	let error = $state('');
	let busy = $state(false);
	let starting = $state(false);
	let opening = 0;

	const ready = $derived(canConnect({ pasting, value, url, busy }));

	async function start() {
		const mine = ++opening;
		url = '';
		starting = true;
		try {
			const next = await startClaudeSignIn();
			if (mine === opening) url = next.url;
		} catch (err) {
			if (mine === opening) error = failureMessage('Sign-in not started', err);
		} finally {
			if (mine === opening) starting = false;
		}
	}

	$effect(() => {
		if (!claudeDialog.open) return;
		untrack(() => {
			pasting = false;
			value = '';
			error = '';
			void start();
		});
	});

	function close() {
		opening++;
		claudeDialog.open = false;
	}

	function toggle() {
		pasting = !pasting;
		value = '';
		error = '';
	}

	async function connect(event: SubmitEvent) {
		event.preventDefault();
		if (!ready) return;
		busy = true;
		error = '';
		try {
			await (pasting ? saveClaudeToken(value) : finishClaudeSignIn(value));
			await refreshClaude();
			pushToast('Claude connected', 'success', 4000);
			close();
		} catch (err) {
			error = failureMessage('Claude not connected', err);
			value = '';
			if (!pasting) void start();
		} finally {
			busy = false;
		}
	}
</script>

<svelte:window onkeydown={(e) => claudeDialog.open && e.key === 'Escape' && close()} />

{#if claudeDialog.open}
	<button class="overlay" onclick={close} aria-label="Close dialog"></button>
	<div class="connect" role="dialog" aria-modal="true" aria-labelledby="connect-title">
		<h3 id="connect-title" class="connect__title">Connect Claude</h3>
		<form class="connect__form" onsubmit={connect}>
			{#if !pasting}
				{#if url}
					<a class="btn-secondary connect__link" href={url} target="_blank" rel="noopener noreferrer">
						Sign in to Claude ↗
					</a>
				{:else if starting}
					<span class="connect__wait" role="status"><Spinner /> Loading</span>
				{:else}
					<button type="button" class="btn-secondary connect__link" onclick={() => { error = ''; void start(); }}>
						Retry
					</button>
				{/if}
			{/if}
			<label class="connect__label" for="connect-value">{pasting ? 'Token' : 'Code'}</label>
			<input
				id="connect-value"
				class="connect__input"
				type={pasting ? 'password' : 'text'}
				autocomplete="off"
				spellcheck="false"
				placeholder={pasting ? 'sk-ant-oat01-…' : ''}
				bind:value
			/>
			{#if pasting}
				<p class="connect__note">Printed by <code>claude setup-token</code>.</p>
			{/if}
			{#if error}
				<p class="connect__error" role="alert">{error}</p>
			{/if}
			<div class="connect__actions">
				<button type="button" class="btn-ghost connect__other" disabled={busy} onclick={toggle}>
					{pasting ? 'Sign in instead' : 'Paste a token instead'}
				</button>
				<button type="button" class="btn-secondary" onclick={close}>Cancel</button>
				<button type="submit" class="btn-primary" disabled={!ready}>
					{#if busy}<Spinner />{/if}
					Connect
				</button>
			</div>
		</form>
	</div>
{/if}

<style lang="scss">
	.overlay {
		position: fixed;
		inset: 0;
		z-index: 50;
		background: rgba($neutral-900, 0.4);
		border: none;
		cursor: default;
	}

	.connect {
		position: fixed;
		top: 50%;
		left: 50%;
		transform: translate(-50%, -50%);
		z-index: 51;
		width: min(440px, 92vw);
		max-height: 90vh;
		overflow-y: auto;
		background: $neutral-0;
		border: 1px solid $neutral-200;
		border-radius: $radius-2xl;
		box-shadow: $shadow-lg;
		padding: $space-5;

		&__title {
			margin: 0 0 $space-4;
			font-size: $text-lg;
			font-weight: $font-semibold;
			color: $neutral-900;
		}

		&__form {
			display: flex;
			flex-direction: column;
			gap: $space-2;
		}

		&__link {
			justify-content: center;
			text-align: center;
			margin-bottom: $space-2;
		}

		&__wait {
			display: flex;
			align-items: center;
			justify-content: center;
			gap: $space-2;
			margin-bottom: $space-2;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__label {
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-700;
		}

		&__input {
			@include input-base;
		}

		&__note {
			margin: 0;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__error {
			margin: 0;
			padding: $space-3;
			font-size: $text-sm;
			color: $error-700;
			background: $error-50;
			border: 1px solid $error-100;
			border-radius: $radius-lg;
			overflow-wrap: anywhere;
		}

		&__actions {
			display: flex;
			flex-wrap: wrap;
			justify-content: flex-end;
			gap: $space-2;
			margin-top: $space-2;
		}

		&__other {
			margin-right: auto;
		}
	}
</style>
