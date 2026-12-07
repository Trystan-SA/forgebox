<script lang="ts">
	import { page } from '$app/state';
	import { afterNavigate, goto } from '$app/navigation';
	import { onMount } from 'svelte';
	import Gate from '#lib/components/Gate.svelte';
	import ProjectForm from '#lib/components/work/ProjectForm.svelte';
	import Sidebar from '#lib/components/Sidebar.svelte';
	import StatusBar from '#lib/components/StatusBar.svelte';
	import TopBar from '#lib/components/TopBar.svelte';
	import Toasts from '#lib/components/Toasts.svelte';
	import { userRole } from '#lib/stores/auth';
	import { projectStore, loadProjects } from '#lib/stores/projects.svelte';
	import { canAddProject } from '#lib/work/projects';
	import { rememberLocation } from '#lib/work/settingsReturn';
	import { factoryStore, loadFactories, addFactory } from '#lib/stores/factories.svelte';
	import { factoryLinks } from '#lib/work/nav';
	import { loadProviders } from '#lib/stores/providers.svelte';
	import { loadGitHub } from '#lib/stores/github.svelte';
	import { failureMessage } from '#lib/work/errors';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import type { Snippet } from 'svelte';

	interface Props {
		children: Snippet;
	}

	let { children }: Props = $props();

	const isWorkbench = $derived(page.url.pathname.startsWith('/workbench'));
	const isSettings = $derived(page.url.pathname.startsWith('/settings'));
	const isEditor = $derived(
		/^\/apps\/new$/.test(page.url.pathname) ||
		/^\/apps\/[^/]+$/.test(page.url.pathname)
	);
	const isFactory = $derived(page.url.pathname === '/factory');
	const isFullscreen = $derived(isWorkbench || isEditor || isFactory);
	afterNavigate((nav) => {
		if (nav.to) rememberLocation(nav.to.url);
	});

	let sidebarCollapsed = $state(false);
	let projectsError = $state<string | null>(null);

	$effect(() => {
		if (isEditor) sidebarCollapsed = true;
	});

	async function fetchProjects() {
		projectsError = null;
		try {
			await loadProjects();
		} catch (err) {
			projectsError = failureMessage('Projects not loaded', err);
		}
	}

	onMount(() => {
		void fetchProjects();
		void loadProviders();
	});

	$effect(() => {
		if (canAddProject($userRole)) void loadGitHub();
	});

	$effect(() => {
		const id = projectStore.selectedId;
		if (id) {
			loadFactories(id).catch((err) =>
				pushToast(failureMessage('Factories not loaded', err), 'error', 5000)
			);
		}
	});

	async function newFactory(name: string): Promise<boolean> {
		const projectId = projectStore.selectedId;
		if (!projectId) return false;
		try {
			const created = await addFactory(projectId, name);
			await goto(`/factory?factory=${created.id}&edit`);
			return true;
		} catch (err) {
			pushToast(failureMessage('Factory not created', err), 'error', 5000);
			return false;
		}
	}

	const navGroups = $derived([
		{
			label: 'Overview',
			items: [
				{
					name: 'Factory', href: '/factory',
					icon: 'M12 3l9 5-9 5-9-5z M3 12l9 5 9-5 M3 16l9 5 9-5',
					children: factoryLinks(factoryStore.factories, page.url.pathname, page.url.searchParams.get('factory')),
					add: { label: 'New factory', placeholder: 'Product factory', onadd: newFactory }
				},
				{ name: 'Dashboard', href: '/dashboard', icon: 'M3 12l2-2m0 0l7-7 7 7M5 10v10a1 1 0 001 1h3m10-11l2 2m-2-2v10a1 1 0 01-1 1h-3m-4 0h4' }
			]
		},
		{
			label: 'Build',
			items: [
				{ name: 'Apps', href: '/apps', icon: 'M4 5a1 1 0 011-1h14a1 1 0 011 1v2a1 1 0 01-1 1H5a1 1 0 01-1-1V5zM4 13a1 1 0 011-1h6a1 1 0 011 1v6a1 1 0 01-1 1H5a1 1 0 01-1-1v-6zM16 13a1 1 0 011-1h2a1 1 0 011 1v6a1 1 0 01-1 1h-2a1 1 0 01-1-1v-6z' },
				{ name: 'Skills', href: '/skills', icon: 'M12 3l2.5 5.5L20 9l-4 4 1 6-5-3-5 3 1-6-4-4 5.5-.5z' }
			]
		}
	]);
</script>

<div class="layout">
	{#if projectsError}
		<main class="layout__gate">
			<div class="layout__error">
				<LoadError message={projectsError} onaction={fetchProjects} />
			</div>
		</main>
	{:else if !projectStore.loaded}
		<main class="layout__gate"></main>
	{:else if !projectStore.selectedId}
		<Gate title="No project yet">
			{#if canAddProject($userRole)}
				<ProjectForm />
			{:else}
				<p>
					A project is a GitHub repository ForgeBox works on. An administrator or a manager must add
					one.
				</p>
			{/if}
		</Gate>
	{:else}
		{#if !isSettings}
			<TopBar />
		{/if}
		<div class="layout__body">
			{#if !isWorkbench && !isSettings}
				<Sidebar groups={navGroups} brand={false} bind:collapsed={sidebarCollapsed} />
			{/if}
			<div class="layout__main">
				<main class="layout__content" class:layout__content--fullscreen={isFullscreen}>
					{#key projectStore.selectedId}
						{@render children()}
					{/key}
				</main>
			</div>
		</div>
		<StatusBar />
	{/if}
</div>

<Toasts />

<style lang="scss">
	.layout {
		display: flex;
		flex-direction: column;
		height: 100vh;
		overflow: hidden;

		&__gate {
			flex: 1;
			@include flex-center;
			padding: $space-6;
			background: $neutral-50;
		}

		&__error {
			width: 100%;
			max-width: 28rem;
		}

		&__body {
			flex: 1;
			display: flex;
			min-height: 0;
		}

		&__main {
			flex: 1;
			min-width: 0;
			display: flex;
			flex-direction: column;
			overflow: hidden;
		}

		&__content {
			flex: 1;
			overflow-y: auto;
			@include scrollbar-thin;
			padding: $space-8 $space-6;

			&--fullscreen {
				padding: 0;
				overflow: hidden;
			}
		}
	}
</style>
