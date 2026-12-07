<script lang="ts">
	import type { GitHubRepository, Project } from '#lib/api/types';
	import { listGitHubRepositories } from '#lib/api/client';
	import GitHubAccount from '#lib/components/work/GitHubAccount.svelte';
	import RepositoryPicker from '#lib/components/work/RepositoryPicker.svelte';
	import { githubStore } from '#lib/stores/github.svelte';
	import { addProject, projectStore } from '#lib/stores/projects.svelte';
	import { addable, installLinks } from '#lib/work/github';
	import { failureMessage } from '#lib/work/errors';

	interface Props {
		onadded?: (project: Project) => void;
	}

	let { onadded }: Props = $props();

	let repository = $state('');
	let error = $state<string | null>(null);
	let busy = $state(false);
	let repositories = $state<GitHubRepository[]>([]);
	let repositoriesError = $state<string | null>(null);

	const linked = $derived(githubStore.apps.length > 0 || githubStore.connections.length > 0);
	const choices = $derived(addable(repositories, projectStore.projects));
	const links = $derived(installLinks(githubStore.shared, githubStore.apps));

	$effect(() => {
		if (!choices.some((repo) => repo.repository === repository)) {
			repository = choices[0]?.repository ?? '';
		}
	});

	$effect(() => {
		if (!githubStore.loaded) return;
		if (!linked) {
			repositories = [];
			repositoriesError = null;
			return;
		}
		void loadRepositories();
	});

	async function loadRepositories() {
		try {
			repositories = await listGitHubRepositories();
			repositoriesError = null;
		} catch (err) {
			repositoriesError = failureMessage('GitHub repositories not loaded', err);
		}
	}

	async function add(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			const project = await addProject(repository);
			onadded?.(project);
		} catch (err) {
			error = failureMessage('Project not added', err);
		} finally {
			busy = false;
		}
	}
</script>

<div class="project-form">
	{#if !linked && githubStore.loaded}
		<p>
			A project is a GitHub repository ForgeBox works on. Connect GitHub, then choose which
			repositories ForgeBox can access.
		</p>
	{/if}

	<GitHubAccount />

	{#if choices.length > 0}
		<form class="project-form__add" onsubmit={add}>
			<div class="project-form__field">
				<label for="project-repository">Git repository</label>
				<RepositoryPicker id="project-repository" {choices} bind:value={repository} links={githubStore.connections.length > 0 ? links : []} />
				<p class="project-form__hint">Only the repositories ForgeBox has access to on GitHub are listed.</p>
			</div>

			{#if error}
				<p class="project-form__error">{error}</p>
			{/if}

			<button type="submit" class="btn-primary" disabled={busy}>Add project</button>
		</form>
	{:else if linked && !repositoriesError}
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

	{#if repositoriesError}
		<p class="project-form__error">{repositoriesError}</p>
	{/if}
</div>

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
			flex-direction: column;
			gap: $space-2;

			a {
				text-decoration: none;
			}
		}
	}
</style>
