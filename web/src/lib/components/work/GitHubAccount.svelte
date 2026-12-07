<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import type { GitHubDevice } from '#lib/api/types';
	import { deleteGitHubConnection, pollGitHubDevice, startGitHubDevice } from '#lib/api/client';
	import { githubStore, loadGitHub, refreshGitHub } from '#lib/stores/github.svelte';
	import type { Wait } from '#lib/work/device';
	import { afterAnswer, afterFailure, expiryMinutes, pollDelay } from '#lib/work/device';
	import { STATE_KEY, canConnect, manifest, randomHex, registrationUrl, validOrganisation } from '#lib/work/github';
	import { describeError, failureMessage } from '#lib/work/errors';
	import LoadError from '#lib/components/LoadError.svelte';

	interface Props {
		manage?: boolean;
	}

	let { manage = false }: Props = $props();

	let device = $state<GitHubDevice | null>(null);
	let wait: Wait = { interval: 0, failures: 0 };
	let timer: ReturnType<typeof setTimeout> | undefined;
	let stopped = false;
	let githubError = $state<string | null>(null);
	let choosingOrganisation = $state(false);
	let organisation = $state('');
	let ticket = $state({ state: '', manifest: '' });

	const linked = $derived(githubStore.apps.length > 0 || githubStore.connections.length > 0);
	const connectable = $derived(canConnect(linked, manage));
	const owner = $derived(organisation.trim());
	const personal = $derived(registrationUrl('', ticket.state));
	const registration = $derived(registrationUrl(owner, ticket.state));

	onMount(() => {
		ticket = {
			state: randomHex(16),
			manifest: JSON.stringify(manifest(window.location.origin, randomHex(3)))
		};
		void loadGitHub();
	});

	onDestroy(() => {
		stopped = true;
		clearTimeout(timer);
	});

	async function sign() {
		githubError = null;
		try {
			device = await startGitHubDevice();
			wait = { interval: device.interval, failures: 0 };
			timer = setTimeout(poll, pollDelay(wait.interval));
		} catch (err) {
			githubError = failureMessage('GitHub not reached', err);
		}
	}

	async function poll() {
		if (!device || stopped) return;
		let step;
		try {
			const answer = await pollGitHubDevice(device.handle);
			if (stopped) return;
			step = afterAnswer(answer.status, wait);
		} catch (err) {
			if (stopped) return;
			step = afterFailure(wait, describeError(err));
		}
		if (step.kind === 'wait') {
			wait = step.wait;
			timer = setTimeout(poll, pollDelay(wait.interval));
			return;
		}
		device = null;
		if (step.kind === 'stop') {
			githubError = step.message;
			return;
		}
		await refreshGitHub();
	}

	async function disconnect(id: string) {
		githubError = null;
		try {
			await deleteGitHubConnection(id);
			await refreshGitHub();
		} catch (err) {
			githubError = failureMessage('GitHub account not disconnected', err);
		}
	}

	function leave(event: SubmitEvent, named: boolean) {
		if (named && !validOrganisation(owner)) {
			event.preventDefault();
			githubError = 'This is not an organisation name.';
			return;
		}
		sessionStorage.setItem(STATE_KEY, ticket.state);
	}
</script>

<div class="account">
	{#if githubStore.error && !githubStore.loaded}
		<LoadError message={githubStore.error} onaction={refreshGitHub} />
	{:else if githubStore.loaded}
		{#if githubStore.connections.length > 0}
			<ul class="account__connections">
				{#each githubStore.connections as connection (connection.id)}
					<li>
						<span class="account__avatar" aria-hidden="true">{connection.login.charAt(0).toUpperCase()}</span>
						<span class="account__who">
							<strong>{connection.login}</strong>
							<span>Connected to GitHub</span>
						</span>
						<button type="button" class="btn-ghost account__small" onclick={() => disconnect(connection.id)}>
							Disconnect
						</button>
					</li>
				{/each}
			</ul>
		{/if}

		{#if githubError}
			<p class="account__error">{githubError}</p>
		{/if}

		{#if connectable && githubStore.shared?.available}
			{#if device}
				<div class="account__device">
					<p>
						To link your GitHub account, open GitHub and enter this code. ForgeBox continues on its
						own once you confirm.
					</p>
					<span class="account__code">{device.user_code}</span>
					<a href={device.verification_uri} target="_blank" rel="noopener noreferrer">Open GitHub</a>
					<p class="account__hint">The code works for {expiryMinutes(device.expires_in)} minutes.</p>
				</div>
			{:else}
				<button type="button" class={linked ? 'btn-secondary' : 'btn-primary'} onclick={sign}>
					Connect GitHub
				</button>
			{/if}
		{:else if connectable}
			<form method="post" action={personal} onsubmit={(event) => leave(event, false)}>
				<input type="hidden" name="manifest" value={ticket.manifest} />
				<button type="submit" class={linked ? 'btn-secondary' : 'btn-primary'} disabled={ticket.state === ''}>
					Connect GitHub
				</button>
			</form>

			{#if choosingOrganisation}
				<form class="account__form" method="post" action={registration} onsubmit={(event) => leave(event, true)}>
					<input type="hidden" name="manifest" value={ticket.manifest} />
					<div class="account__field">
						<label for="github-organisation">Organisation</label>
						<p class="account__hint">GitHub will create the app for this organisation.</p>
						<input
							id="github-organisation"
							bind:value={organisation}
							oninput={() => (githubError = null)}
							placeholder="acme"
							autocomplete="off"
							spellcheck="false"
							required
						/>
					</div>
					<button type="submit" class="btn-secondary">Continue to GitHub</button>
				</form>
			{:else}
				<button type="button" class="account__link" onclick={() => (choosingOrganisation = true)}>
					Connect an organisation
				</button>
			{/if}
		{/if}
	{/if}
</div>

<style lang="scss">
	.account {
		display: flex;
		flex-direction: column;
		gap: $space-5;
		font-size: $text-sm;
		line-height: $leading-normal;
		color: $neutral-500;
		text-align: left;

		&__form {
			display: flex;
			flex-direction: column;
			gap: $space-5;
		}

		&__field {
			display: flex;
			flex-direction: column;
			gap: $space-2;

			label {
				font-size: $text-sm;
				font-weight: $font-medium;
				color: $neutral-700;
			}

			input {
				@include input-base;
			}
		}

		&__device {
			display: flex;
			flex-direction: column;
			align-items: flex-start;
			gap: $space-2;

			a {
				font-weight: $font-medium;
				color: $primary-600;
			}
		}

		&__code {
			font-family: $font-mono;
			font-size: $text-2xl;
			font-weight: $font-bold;
			letter-spacing: 0.1em;
			color: $neutral-900;
			user-select: all;
		}

		&__connections {
			display: flex;
			flex-direction: column;
			gap: $space-3;
			padding-bottom: $space-5;
			border-bottom: 1px solid $neutral-200;
			list-style: none;

			li {
				display: flex;
				align-items: center;
				gap: $space-3;
			}
		}

		&__avatar {
			@include flex-center;
			width: 2.25rem;
			height: 2.25rem;
			flex-shrink: 0;
			font-weight: $font-semibold;
			color: $primary-600;
			background: $primary-100;
			border-radius: $radius-full;
		}

		&__who {
			display: flex;
			flex: 1;
			flex-direction: column;
			min-width: 0;

			strong {
				font-weight: $font-semibold;
				color: $neutral-900;
				@include truncate;
			}

			span {
				font-size: $text-xs;
			}
		}

		&__small {
			padding: $space-1 $space-3;
			font-size: $text-xs;
		}

		&__hint {
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__link {
			align-self: center;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $primary-600;
		}

		&__error {
			padding: $space-3;
			font-size: $text-sm;
			color: $error-700;
			background: $error-50;
			border: 1px solid $error-100;
			border-radius: $radius-lg;
		}
	}
</style>
