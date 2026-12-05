<script lang="ts">
	import { onMount } from 'svelte';
	import type { GitHubApp, GitHubRepository, Project } from '$lib/api/types';
	import { listGitHubApps, listGitHubRepositories } from '$lib/api/client';
	import { addProject, projectStore } from '$lib/stores/projects.svelte';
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
	let repositories = $state<GitHubRepository[]>([]);
	let githubError = $state<string | null>(null);
	let connecting = $state(false);
	let organisation = $state('');
	let ticket = $state({ state: '', manifest: '' });

	const owner = $derived(organisation.trim());
	const registration = $derived(registrationUrl(owner, ticket.state));
	const choices = $derived(addable(repositories, projectStore.projects));

	$effect(() => {
		if (!choices.some((repo) => repo.repository === repository)) {
			repository = choices[0]?.repository ?? '';
		}
	});

	onMount(async () => {
		try {
			apps = await listGitHubApps();
			if (apps.length > 0) repositories = await listGitHubRepositories();
		} catch (err) {
			githubError = err instanceof Error ? err.message : 'GitHub repositories not loaded';
		} finally {
			loaded = true;
		}
	});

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

	function connect() {
		ticket = {
			state: randomHex(16),
			manifest: JSON.stringify(manifest(window.location.origin, randomHex(3)))
		};
		githubError = null;
		connecting = true;
	}

	function leave(event: SubmitEvent) {
		if (owner !== '' && !validOrganisation(owner)) {
			event.preventDefault();
			githubError = 'This is not an organisation name.';
			return;
		}
		sessionStorage.setItem(STATE_KEY, ticket.state);
	}
</script>

{#if loaded}
	<div class="project-form">
		{#if choices.length > 0}
			<form class="project-form__add" onsubmit={add}>
				<div class="project-form__field">
					<label for="project-repository">Git repository</label>
					<select id="project-repository" bind:value={repository}>
						{#each choices as repo (repo.repository)}
							<option value={repo.repository}>{repo.name}{repo.private ? ' · private' : ''}</option>
						{/each}
					</select>
				</div>

				{#if error}
					<p class="project-form__error">{error}</p>
				{/if}

				<button type="submit" class="btn-primary" disabled={busy}>Add project</button>
			</form>
		{:else if apps.length > 0 && !githubError}
			<p>No repository to add.</p>
		{/if}

		{#if apps.length > 0}
			<div class="project-form__accounts">
				<span>Choose repositories</span>
				{#each apps as app (app.id)}
					<a href={app.install_url}>{app.owner}</a>
				{/each}
			</div>
		{/if}

		{#if githubError}
			<p class="project-form__error">{githubError}</p>
		{/if}

		{#if connecting}
			<form class="project-form__add" method="post" action={registration} onsubmit={leave}>
				<input type="hidden" name="manifest" value={ticket.manifest} />
				<div class="project-form__field">
					<label for="github-organisation">Organisation</label>
					<input
						id="github-organisation"
						bind:value={organisation}
						oninput={() => (githubError = null)}
						placeholder="acme"
						autocomplete="off"
						spellcheck="false"
					/>
					<p class="project-form__hint">Empty for your own account.</p>
				</div>
				<button type="submit" class={apps.length > 0 ? 'btn-secondary' : 'btn-primary'}>Continue to GitHub</button>
			</form>
		{:else}
			<button type="button" class={apps.length > 0 ? 'btn-secondary' : 'btn-primary'} onclick={connect}>
				Connect GitHub
			</button>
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

		&__hint {
			font-size: $text-xs;
			color: $neutral-500;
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
