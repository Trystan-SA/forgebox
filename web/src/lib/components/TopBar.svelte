<script lang="ts">
	import { page } from '$app/state';
	import ProjectSwitcher from '$lib/components/work/ProjectSwitcher.svelte';

	const onWorkbench = $derived(page.url.pathname.startsWith('/workbench'));
</script>

<header class="topbar">
	<ProjectSwitcher />

	<nav class="topbar__modes" aria-label="Mode">
		<a href="/workbench" class="topbar__mode" class:topbar__mode--on={onWorkbench} aria-current={onWorkbench ? 'page' : undefined}>
			<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
				<path d="M3 9h18M5 9v10M19 9v10M5 14h14M8 9V5h8v4" />
			</svg>
			Workbench
		</a>
		<a href="/factory" class="topbar__mode" class:topbar__mode--on={!onWorkbench} aria-current={onWorkbench ? undefined : 'page'}>
			<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
				<path d="M3 21V10l6 4v-4l6 4V5h6v16H3zM8 17h2M14 17h2" />
			</svg>
			Factory
		</a>
	</nav>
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
