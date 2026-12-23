<script lang="ts">
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import ProjectSwitcher from '#lib/components/work/ProjectSwitcher.svelte';
	import { watchWork, workStore } from '#lib/stores/work.svelte';
	import { projectStore } from '#lib/stores/projects.svelte';
	import { allWorkLabel, attention } from '#lib/work/units';

	interface Props {
		project?: boolean;
	}

	let { project = true }: Props = $props();

	const onWorkbench = $derived(page.url.pathname.startsWith('/workbench'));
	const onWork = $derived(page.url.pathname === '/work');
	const needing = $derived(attention(workStore.units).length);

	$effect(() => {
		const id = projectStore.selectedId;
		if (id) return untrack(() => watchWork(id));
	});
</script>

<header class="topbar">
	{#if project}
		<ProjectSwitcher />
	{:else}
		<span></span>
	{/if}

	<nav class="topbar__modes" aria-label="Mode">
		<a href="/workbench" class="topbar__mode" class:topbar__mode--on={onWorkbench} aria-current={onWorkbench ? 'page' : undefined}>
			<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
				<rect x="3" y="4" width="18" height="16" rx="2" />
				<path d="M7 9l3 3-3 3M13 15h4" />
			</svg>
			Workbench
		</a>
		<a href="/factory" class="topbar__mode" class:topbar__mode--on={!onWorkbench} aria-current={onWorkbench ? undefined : 'page'}>
			<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
				<path d="M12 3l9 5-9 5-9-5z" />
				<path d="M3 12l9 5 9-5M3 16l9 5 9-5" />
			</svg>
			Factory
		</a>
	</nav>

	<a href="/work" class="topbar__work" class:topbar__work--on={onWork} aria-current={onWork ? 'page' : undefined} aria-label={allWorkLabel(needing)} title={allWorkLabel(needing)}>
		<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
			<path d="M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5M12 7v5l3 2" />
		</svg>
		<span class="topbar__work-label">All work</span>
		{#if needing > 0}
			<span class="topbar__count" aria-hidden="true">{needing}</span>
		{/if}
	</a>
</header>

<style lang="scss">
	.topbar {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
		gap: $space-2;
		align-items: center;
		flex-shrink: 0;
		height: $topbar-height;
		padding: 0 $space-4;
		border-bottom: 1px solid $neutral-200;
		background: $neutral-0;

		&__work {
			justify-self: end;
			display: inline-flex;
			align-items: center;
			gap: $space-2;
			padding: $space-2 $space-3;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-700;
			white-space: nowrap;
			text-decoration: none;
			border: 1px solid $neutral-200;
			border-radius: $radius-lg;

			&:hover { background: $neutral-50; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&--on,
			&--on:hover {
				color: $primary-700;
				background: $primary-50;
				border-color: $primary-300;
			}
		}

		&__count {
			min-width: 1.25rem;
			padding: 0 $space-1;
			font-size: $text-xs;
			font-weight: $font-semibold;
			line-height: 1.25rem;
			text-align: center;
			color: $neutral-0;
			background: $warning-700;
			border-radius: 999px;
		}

		&__work-label {
			display: none;

			@include md { display: inline; }
		}

		&__modes {
			display: flex;
			gap: $space-1;
			padding: $space-1;
			background: $neutral-100;
			border-radius: $radius-xl;
		}

		&__mode {
			display: inline-flex;
			align-items: center;
			gap: $space-2;
			padding: $space-2 $space-4;
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-600;
			text-decoration: none;
			border-radius: $radius-lg;
			transition: background $transition-fast, color $transition-fast;

			&:hover { color: $neutral-900; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&--on,
			&--on:hover {
				background: $neutral-0;
				color: $primary-700;
				box-shadow: $shadow-sm;
			}
		}
	}
</style>
