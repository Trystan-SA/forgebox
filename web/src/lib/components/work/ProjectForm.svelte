<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import type {
		GitHubApp,
		GitHubConnection,
		GitHubDevice,
		GitHubRepository,
		GitHubShared,
		Project
	} from '$lib/api/types';
	import {
		getGitHubShared,
		deleteGitHubConnection,
		listGitHubApps,
		listGitHubConnections,
		listGitHubRepositories,
		pollGitHubDevice,
		startGitHubDevice
	} from '$lib/api/client';
	import { addProject, projectStore } from '$lib/stores/projects.svelte';
	import type { Wait } from '$lib/work/device';
	import { afterAnswer, afterFailure, expiryMinutes, pollDelay } from '$lib/work/device';
	import {
		STATE_KEY,
		addable,
		manifest,
		randomHex,
		registrationUrl,
		validOrganisation
	} from '$lib/work/github';

	interface Props {
		onadded?: (project: Project) => void;
	}

	let { onadded }: Props = $props();

	let repository = $state('');
	let error = $state<string | null>(null);
	let busy = $state(false);

	let loaded = $state(false);
	let apps = $state<GitHubApp[]>([]);
	let shared = $state<GitHubShared | null>(null);
	let connections = $state<GitHubConnection[]>([]);
	let device = $state<GitHubDevice | null>(null);
	let wait: Wait = { interval: 0, failures: 0 };
	let timer: ReturnType<typeof setTimeout> | undefined;
	let stopped = false;
	let repositories = $state<GitHubRepository[]>([]);
	let githubError = $state<string | null>(null);
	let choosingOrganisation = $state(false);
	let organisation = $state('');
	let ticket = $state({ state: '', manifest: '' });

	const linked = $derived(apps.length > 0 || connections.length > 0);
	const owner = $derived(organisation.trim());
	const personal = $derived(registrationUrl('', ticket.state));
	const registration = $derived(registrationUrl(owner, ticket.state));
	const choices = $derived(addable(repositories, projectStore.projects));

	$effect(() => {
		if (!choices.some((repo) => repo.repository === repository)) {
			repository = choices[0]?.repository ?? '';
		}
	});

	onMount(async () => {
		ticket = {
			state: randomHex(16),
			manifest: JSON.stringify(manifest(window.location.origin, randomHex(3)))
		};
		try {
			shared = await getGitHubShared();
			await load();
		} catch (err) {
			githubError = err instanceof Error ? err.message : 'GitHub repositories not loaded';
		} finally {
			loaded = true;
		}
	});

	onDestroy(() => {
		stopped = true;
		clearTimeout(timer);
	});

	async function load() {
		[apps, connections] = await Promise.all([listGitHubApps(), listGitHubConnections()]);
		repositories = linked ? await listGitHubRepositories() : [];
	}

	async function sign() {
		githubError = null;
		try {
			device = await startGitHubDevice();
			wait = { interval: device.interval, failures: 0 };
			timer = setTimeout(poll, pollDelay(wait.interval));
		} catch (err) {
			githubError = err instanceof Error ? err.message : 'GitHub not reached';
		}
	}

	async function poll() {
		if (!device || stopped) return;
		let step;
		try {
			const answer = await pollGitHubDevice(device.handle);
			if (stopped) return;
			step = afterAnswer(answer.status, wait);
		} catch {
			if (stopped) return;
			step = afterFailure(wait);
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
		try {
			await load();
		} catch (err) {
			githubError = err instanceof Error ? err.message : 'GitHub repositories not loaded';
		}
	}

	async function disconnect(id: string) {
		githubError = null;
		try {
			await deleteGitHubConnection(id);
			await load();
		} catch (err) {
			githubError = err instanceof Error ? err.message : 'GitHub account not disconnected';
		}
	}

	async function add(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			onadded?.(await addProject(repository));
		} catch (err) {
			error = err instanceof Error ? err.message : 'Project not added';
		} finally {
			busy = false;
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

{#if loaded}
	<div class="project-form">
		{#if !linked && !device}
			<p>
				A project is a GitHub repository ForgeBox works on. Connect GitHub, then choose which
				repositories ForgeBox can access.
			</p>
		{/if}

		{#if connections.length > 0}
			<ul class="project-form__connections">
				{#each connections as connection (connection.id)}
					<li>
						Connected as <strong>{connection.login}</strong>
						<button type="button" class="project-form__link" onclick={() => disconnect(connection.id)}>
							Disconnect
						</button>
					</li>
				{/each}
			</ul>
		{/if}

		{#if choices.length > 0}
			<form class="project-form__add" onsubmit={add}>
				<div class="project-form__field">
					<label for="project-repository">Git repository</label>
					<select id="project-repository" bind:value={repository}>
						{#each choices as repo (repo.repository)}
							<option value={repo.repository}>{repo.name}{repo.private ? ' · private' : ''}</option>
						{/each}
					</select>
					<p class="project-form__hint">Only the repositories ForgeBox has access to on GitHub are listed.</p>
				</div>

				{#if error}
					<p class="project-form__error">{error}</p>
				{/if}

				<button type="submit" class="btn-primary" disabled={busy}>Add project</button>
			</form>
		{:else if linked && !githubError}
			<p>
				No repository to add. ForgeBox only sees the repositories you gave it access to on GitHub:
				choose which ones below.
			</p>
		{/if}

		{#if shared?.available && connections.length > 0}
			<div class="project-form__accounts">
				<a href={shared.install_url}>Choose repositories on GitHub</a>
			</div>
		{/if}

		{#if apps.length > 0}
			<div class="project-form__accounts">
				<span>Choose repositories on GitHub for</span>
				{#each apps as app (app.id)}
					<a href={app.install_url}>{app.owner}</a>
				{/each}
			</div>
		{/if}

		{#if githubError}
			<p class="project-form__error">{githubError}</p>
		{/if}

		{#if shared?.available}
			{#if device}
				<div class="project-form__device">
					<p>
						To link your GitHub account, open GitHub and enter this code. ForgeBox continues on its
						own once you confirm.
					</p>
					<span class="project-form__code">{device.user_code}</span>
					<a href={device.verification_uri} target="_blank" rel="noopener noreferrer">Open GitHub</a>
					<p class="project-form__hint">The code works for {expiryMinutes(device.expires_in)} minutes.</p>
				</div>
			{:else}
				<button type="button" class={linked ? 'btn-secondary' : 'btn-primary'} onclick={sign}>
					Connect GitHub
				</button>
			{/if}
		{:else}
			<form method="post" action={personal} onsubmit={(event) => leave(event, false)}>
				<input type="hidden" name="manifest" value={ticket.manifest} />
				<button type="submit" class={linked ? 'btn-secondary' : 'btn-primary'} disabled={ticket.state === ''}>
					Connect GitHub
				</button>
			</form>

			{#if choosingOrganisation}
				<form class="project-form__add" method="post" action={registration} onsubmit={(event) => leave(event, true)}>
					<input type="hidden" name="manifest" value={ticket.manifest} />
					<div class="project-form__field">
						<label for="github-organisation">Organisation</label>
						<p class="project-form__hint">GitHub will create the app for this organisation.</p>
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
				<button type="button" class="project-form__link" onclick={() => (choosingOrganisation = true)}>
					Connect an organisation
				</button>
			{/if}
		{/if}
	</div>
{/if}

<style lang="scss">
	.project-form {
		display: flex;
		flex-direction: column;
		gap: $space-4;
		font-size: $text-sm;
		color: $neutral-500;

		&__add {
			display: flex;
			flex-direction: column;
			gap: $space-4;
		}

		&__field {
			display: flex;
			flex-direction: column;
			gap: $space-1;

			label {
				font-size: $text-sm;
				font-weight: $font-medium;
				color: $neutral-700;
			}

			input,
			select {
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
			gap: $space-1;
			list-style: none;

			li {
				display: flex;
				flex-wrap: wrap;
				align-items: baseline;
				gap: $space-2;
			}

			strong {
				color: $neutral-700;
			}
		}

		&__hint {
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__link {
			align-self: flex-start;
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

		&__accounts {
			display: flex;
			flex-wrap: wrap;
			gap: $space-1 $space-3;

			a {
				font-weight: $font-medium;
				color: $primary-600;
			}
		}
	}
</style>
