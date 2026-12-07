<script lang="ts">
	import { tick } from 'svelte';
	import { userRole } from '#lib/stores/auth';
	import { projectStore, selectProject } from '#lib/stores/projects.svelte';
	import { canAddProject, repositoryLabel } from '#lib/work/projects';
	import { moveIndex } from '#lib/work/picker';

	interface Props {
		inverse?: boolean;
	}

	let { inverse = false }: Props = $props();

	let open = $state(false);
	let root = $state<HTMLElement | null>(null);
	let trigger = $state<HTMLButtonElement | null>(null);
	let items = $state<HTMLButtonElement[]>([]);

	const selected = $derived(
		projectStore.projects.find((p) => p.id === projectStore.selectedId) ?? null
	);

	async function show() {
		open = true;
		await tick();
		const index = projectStore.projects.findIndex((p) => p.id === projectStore.selectedId);
		items[Math.max(0, index)]?.focus();
	}

	function close(refocus: boolean) {
		open = false;
		if (refocus) trigger?.focus();
	}

	function choose(id: string) {
		close(true);
		if (id !== projectStore.selectedId) selectProject(id);
	}

	function outside(event: MouseEvent) {
		if (open && root && !root.contains(event.target as Node)) open = false;
	}

	function onkeydown(event: KeyboardEvent) {
		if (!open) return;
		if (event.key === 'Escape') {
			close(true);
			return;
		}
		if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return;
		event.preventDefault();
		const current = items.findIndex((item) => item === document.activeElement);
		items[moveIndex(Math.max(0, current), event.key, items.length)]?.focus();
	}
</script>

<svelte:window onclick={outside} />

<div class="switcher" class:switcher--inverse={inverse} bind:this={root} {onkeydown} role="presentation">
	<button
		bind:this={trigger}
		type="button"
		class="switcher__button"
		aria-haspopup="true"
		aria-expanded={open}
		aria-label="Project"
		onclick={() => (open ? close(false) : show())}
	>
		<span class="switcher__name">{selected?.name}</span>
		<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
			<path d="M6 9l6 6 6-6" />
		</svg>
	</button>

	{#if open}
		<div class="switcher__menu">
			{#if canAddProject($userRole)}
				<a href="/settings?tab=projects" class="switcher__add" onclick={() => (open = false)}>
					<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
						<line x1="12" y1="5" x2="12" y2="19" />
						<line x1="5" y1="12" x2="19" y2="12" />
					</svg>
					Add project
				</a>
			{:else}
				<span class="switcher__caption">Projects</span>
			{/if}
			<ul class="switcher__list">
				{#each projectStore.projects as project, index (project.id)}
					<li>
						<button
							bind:this={items[index]}
							type="button"
							class="switcher__item"
							class:switcher__item--on={project.id === projectStore.selectedId}
							aria-current={project.id === projectStore.selectedId ? 'true' : undefined}
							onclick={() => choose(project.id)}
						>
							<span class="switcher__text">
								<span class="switcher__title">{project.name}</span>
								<span class="switcher__repo">{repositoryLabel(project.repository)}</span>
							</span>
							{#if project.id === projectStore.selectedId}
								<svg class="switcher__check" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12" /></svg>
							{/if}
						</button>
					</li>
				{/each}
			</ul>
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

		&--inverse {
			width: 100%;
		}

		&--inverse &__button {
			width: 100%;
			color: $neutral-100;

			&:hover,
			&[aria-expanded='true'] {
				background: rgba(255, 255, 255, 0.08);
			}

			svg {
				color: $neutral-400;
			}
		}

		&--inverse &__menu {
			right: 0;
			min-width: 0;
		}

		&--inverse &__name {
			max-width: none;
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
			min-width: 16rem;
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

		&__item {
			display: flex;
			align-items: center;
			gap: $space-2;
			width: 100%;
			padding: $space-2 $space-3;
			font-size: $text-sm;
			color: $neutral-700;
			text-align: left;
			background: none;
			border: 0;
			border-radius: $radius-lg;
			cursor: pointer;

			&:hover { background: $neutral-100; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: -2px;
			}

			&--on,
			&--on:hover {
				background: $primary-50;
				color: $primary-700;
			}
		}

		&__text {
			display: flex;
			flex: 1;
			flex-direction: column;
			min-width: 0;
		}

		&__title {
			font-weight: $font-medium;
			@include truncate;
		}

		&__repo {
			font-size: $text-xs;
			color: $neutral-500;
			@include truncate;
		}

		&__check {
			flex-shrink: 0;
			color: $primary-600;
		}

		&__caption {
			display: block;
			padding: $space-1 $space-3 $space-2;
			margin-bottom: $space-1;
			font-size: 11px;
			font-weight: $font-semibold;
			letter-spacing: 0.04em;
			text-transform: uppercase;
			color: $neutral-500;
			border-bottom: 1px solid $neutral-200;
		}

		&__add {
			display: flex;
			align-items: center;
			gap: $space-2;
			padding: $space-2 $space-3;
			margin-bottom: $space-1;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $primary-600;
			text-decoration: none;
			border-bottom: 1px solid $neutral-200;
			border-radius: $radius-lg $radius-lg 0 0;
			transition: background $transition-fast;

			svg {
				flex-shrink: 0;
			}

			&:hover {
				background: $neutral-100;
			}

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: -2px;
			}
		}
	}
</style>
