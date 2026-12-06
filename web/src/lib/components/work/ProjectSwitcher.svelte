<script lang="ts">
	import { userRole } from '$lib/stores/auth';
	import { projectStore, selectProject } from '$lib/stores/projects.svelte';
	import { canAddProject } from '$lib/work/projects';

	let open = $state(false);
	let root = $state<HTMLElement | null>(null);

	const selected = $derived(
		projectStore.projects.find((p) => p.id === projectStore.selectedId) ?? null
	);

	function choose(id: string) {
		open = false;
		if (id !== projectStore.selectedId) selectProject(id);
	}

	function outside(event: MouseEvent) {
		if (open && root && !root.contains(event.target as Node)) open = false;
	}

	function escape(event: KeyboardEvent) {
		if (event.key === 'Escape') open = false;
	}
</script>

<svelte:window onclick={outside} onkeydown={escape} />

<div class="switcher" bind:this={root}>
	<button
		type="button"
		class="switcher__button"
		aria-haspopup="true"
		aria-expanded={open}
		aria-label="Project"
		onclick={() => (open = !open)}
	>
		<span class="switcher__name">{selected?.name}</span>
		<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
			<path d="M6 9l6 6 6-6" />
		</svg>
	</button>

	{#if open}
		<div class="switcher__menu">
			<ul class="switcher__list">
				{#each projectStore.projects as project (project.id)}
					<li>
						<button
							type="button"
							class="switcher__item"
							class:switcher__item--on={project.id === projectStore.selectedId}
							aria-current={project.id === projectStore.selectedId ? 'true' : undefined}
							onclick={() => choose(project.id)}
						>
							{project.name}
						</button>
					</li>
				{/each}
			</ul>
			{#if canAddProject($userRole)}
				<a href="/projects/new" class="switcher__add" onclick={() => (open = false)}>Add project</a>
			{/if}
		</div>
	{/if}
</div>

<style lang="scss">
	.switcher {
		position: relative;
		justify-self: start;
		min-width: 0;

		&__button {
			display: inline-flex;
			align-items: center;
			gap: $space-2;
			max-width: 100%;
			padding: $space-2 $space-3;
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
			background: none;
			border: 1px solid transparent;
			border-radius: $radius-lg;
			cursor: pointer;
			transition: background $transition-fast;

			&:hover,
			&[aria-expanded='true'] {
				background: $neutral-100;
			}

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			svg {
				flex-shrink: 0;
				color: $neutral-500;
			}
		}

		&__name {
			@include truncate;
			max-width: 8rem;

			@include sm { max-width: 14rem; }
		}

		&__menu {
			position: absolute;
			top: calc(100% + #{$space-1});
			left: 0;
			z-index: 20;
			min-width: 14rem;
			padding: $space-1;
			background: $neutral-0;
			border: 1px solid $neutral-200;
			border-radius: $radius-xl;
			box-shadow: $shadow-lg;
		}

		&__list {
			margin: 0;
			padding: 0;
			list-style: none;
			max-height: 16rem;
			overflow-y: auto;
			@include scrollbar-thin;
		}

		&__item,
		&__add {
			display: block;
			width: 100%;
			padding: $space-2 $space-3;
			font-size: $text-sm;
			text-align: left;
			text-decoration: none;
			background: none;
			border: 0;
			border-radius: $radius-lg;
			cursor: pointer;

			&:hover { background: $neutral-100; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: -2px;
			}
		}

		&__item {
			@include truncate;
			color: $neutral-700;

			&--on,
			&--on:hover {
				background: $primary-50;
				color: $primary-700;
				font-weight: $font-medium;
			}
		}

		&__add {
			margin-top: $space-1;
			color: $primary-600;
			border-top: 1px solid $neutral-200;
			border-radius: 0 0 $radius-lg $radius-lg;
		}
	}
</style>
