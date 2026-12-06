<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import type {
		GitHubApp,
		GitHubConnection,
		GitHubDevice,
		GitHubRepository,
		GitHubShared,
		Project
	} from '#lib/api/types';
	import {
		getGitHubShared,
		deleteGitHubConnection,
		listGitHubApps,
		listGitHubConnections,
		listGitHubRepositories,
		pollGitHubDevice,
		startGitHubDevice
	} from '#lib/api/client';
	import RepositoryPicker from '#lib/components/work/RepositoryPicker.svelte';
	import { addProject, projectStore } from '#lib/stores/projects.svelte';
	import type { Wait } from '#lib/work/device';
	import { afterAnswer, afterFailure, expiryMinutes, pollDelay } from '#lib/work/device';
	import {
		STATE_KEY,
		addable,
		installLinks,
		manifest,
		randomHex,
		registrationUrl,
		validOrganisation
	} from '#lib/work/github';
	import { describeError, failureMessage } from '#lib/work/errors';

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
	const links = $derived(installLinks(shared, apps));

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
			githubError = failureMessage('GitHub repositories not loaded', err);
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
		try {
			await load();
		} catch (err) {
			githubError = failureMessage('GitHub repositories not loaded', err);
		}
	}

	async function disconnect(id: string) {
		githubError = null;
		try {
			await deleteGitHubConnection(id);
			await load();
		} catch (err) {
			githubError = failureMessage('GitHub account not disconnected', err);
		}
	}

	async function add(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			onadded?.(await addProject(repository));
		} catch (err) {
			error = failureMessage('Project not added', err);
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
						<span class="project-form__avatar" aria-hidden="true">{connection.login.charAt(0).toUpperCase()}</span>
						<span class="project-form__who">
							<strong>{connection.login}</strong>
							<span>Connected to GitHub</span>
						</span>
						<button type="button" class="btn-ghost project-form__small" onclick={() => disconnect(connection.id)}>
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
					<RepositoryPicker id="project-repository" {choices} bind:value={repository} links={connections.length > 0 ? links : []} />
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
			<div class="project-form__accounts">
				{#each links as link (link.href)}
					<a class="btn-secondary" href={link.href}>{link.label}</a>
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
		@include card;
		display: flex;
		flex-direction: column;
		gap: $space-5;
		width: 100%;
		padding: $space-6;
		font-size: $text-sm;
		line-height: $leading-normal;
		color: $neutral-500;
		text-align: left;

		&__add {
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

		&__accounts {
			display: flex;
			flex-direction: column;
			gap: $space-2;

			a {
				text-decoration: none;
			}
		}
	}
</style>
