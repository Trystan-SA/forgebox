<script lang="ts">
	import type { GitHubRepository } from '#lib/api/types';
	import { filterRepositories, type InstallLink } from '#lib/work/github';
	import { moveIndex } from '#lib/work/picker';

	interface Props {
		id: string;
		choices: GitHubRepository[];
		value: string;
		links?: InstallLink[];
	}

	let { id, choices, value = $bindable(), links = [] }: Props = $props();

	let open = $state(false);
	let active = $state(0);
	let query = $state('');
	let root: HTMLDivElement | undefined = $state();
	let trigger: HTMLButtonElement | undefined = $state();
	let search: HTMLInputElement | undefined = $state();

	const selected = $derived(choices.find((repo) => repo.repository === value));
	const shown = $derived(filterRepositories(choices, query));

	$effect(() => {
		if (open) search?.focus();
	});

	function show() {
		query = '';
		active = Math.max(0, choices.findIndex((repo) => repo.repository === value));
		open = true;
	}

	function close(refocus: boolean) {
		open = false;
		if (refocus) trigger?.focus();
	}

	function pick(repo: GitHubRepository) {
		value = repo.repository;
		close(true);
	}

	function onkeydown(event: KeyboardEvent) {
		if (!open) {
			if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
				event.preventDefault();
				show();
			}
			return;
		}
		if (event.key === 'Escape') {
			event.preventDefault();
			close(true);
		} else if (event.key === 'Enter') {
			event.preventDefault();
			const repo = shown[active];
			if (repo) pick(repo);
		} else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
			event.preventDefault();
			active = moveIndex(active, event.key, shown.length);
		}
	}

	function onfocusout(event: FocusEvent) {
		if (!root?.contains(event.relatedTarget as Node | null)) open = false;
	}
</script>

<div class="picker" bind:this={root} {onkeydown} onfocusout={onfocusout} role="presentation">
	<button
		{id}
		bind:this={trigger}
		type="button"
		class="picker__trigger"
		class:picker__trigger--open={open}
		role="combobox"
		aria-haspopup="listbox"
		aria-expanded={open}
		aria-controls="{id}-list"
		aria-activedescendant={open ? `${id}-option-${active}` : undefined}
		onclick={() => (open ? close(false) : show())}
	>
		<svg class="picker__icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 3v12" /><circle cx="18" cy="6" r="3" /><circle cx="6" cy="18" r="3" /><path d="M18 9a9 9 0 0 1-9 9" /></svg>
		<span class="picker__value">{selected?.name ?? ''}</span>
		<span class="picker__count">{choices.length} available</span>
		<span class="picker__chevron" aria-hidden="true">
			<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9" /></svg>
		</span>
	</button>

	{#if open}
		<div class="picker__panel">
			<input
				bind:this={search}
				bind:value={query}
				oninput={() => (active = 0)}
				type="text"
				class="picker__search"
				placeholder="Search repositories"
				aria-label="Search repositories"
				aria-controls="{id}-list"
				aria-activedescendant={shown.length > 0 ? `${id}-option-${active}` : undefined}
				autocomplete="off"
				spellcheck="false"
			/>
			{#if shown.length === 0}
				<p class="picker__empty">No repository matches.</p>
			{:else}
			<ul id="{id}-list" role="listbox" class="picker__list" aria-label="Git repository">
				{#each shown as repo, index (repo.repository)}
					<!-- svelte-ignore a11y_click_events_have_key_events -->
					<li
						id="{id}-option-{index}"
						role="option"
						aria-selected={repo.repository === value}
						class="picker__option"
						class:picker__option--active={index === active}
						class:picker__option--selected={repo.repository === value}
						onmousedown={(event) => event.preventDefault()}
						onclick={() => pick(repo)}
						onmouseenter={() => (active = index)}
					>
						<span class="picker__name">{repo.name}</span>
						{#if repo.private}
							<span class="picker__badge">private</span>
						{/if}
						<span class="picker__check" aria-hidden="true">
							{#if repo.repository === value}
								<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12" /></svg>
							{/if}
						</span>
					</li>
				{/each}
			</ul>
			{/if}
			{#each links as link (link.href)}
				<a class="picker__link" href={link.href}>
					<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="12" y1="5" x2="12" y2="19" /><line x1="5" y1="12" x2="19" y2="12" /></svg>
					{link.label}
				</a>
			{/each}
		</div>
	{/if}
</div>

<style lang="scss">
	.picker {
		position: relative;

		&__trigger {
			display: flex;
			align-items: center;
			gap: $space-2;
			width: 100%;
			height: 2.75rem;
			padding: 0 $space-1 0 $space-3;
			font-size: $text-sm;
			color: $neutral-900;
			text-align: left;
			background: $neutral-0;
			border: 1px solid $neutral-300;
			border-radius: $radius-lg;
			box-shadow: $shadow-sm;
			cursor: pointer;
			transition: border-color $transition-fast, box-shadow $transition-fast;

			&:hover,
			&--open {
				border-color: $primary-500;
			}

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}
		}

		&__icon {
			flex-shrink: 0;
			color: $neutral-500;
		}

		&__value {
			flex: 1;
			min-width: 0;
			font-weight: $font-medium;
			@include truncate;
		}

		&__count {
			flex-shrink: 0;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__chevron {
			@include flex-center;
			width: 2rem;
			height: 2rem;
			flex-shrink: 0;
			color: $neutral-700;
			background: $neutral-100;
			border-radius: $radius-md;

			svg {
				transition: transform $transition-fast;
			}

			.picker__trigger--open & svg {
				transform: rotate(180deg);
			}
		}

		&__panel {
			position: absolute;
			top: calc(100% + #{$space-1});
			left: 0;
			right: 0;
			z-index: 10;
			display: flex;
			flex-direction: column;
			gap: 2px;
			padding: $space-1;
			background: $neutral-0;
			border: 1px solid $neutral-200;
			border-radius: $radius-xl;
			box-shadow: 0 8px 24px rgba(17, 24, 39, 0.14);
		}

		&__search {
			@include input-base;
			margin-bottom: $space-1;
		}

		&__empty {
			padding: $space-3 $space-2;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__list {
			display: flex;

			flex-direction: column;
			gap: 2px;
			max-height: 15rem;
			overflow-y: auto;
			list-style: none;
			@include scrollbar-thin;
		}

		&__option {
			display: flex;
			align-items: center;
			gap: $space-2;
			min-height: 2.75rem;
			padding: 0 $space-2;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-900;
			border-radius: $radius-lg;
			cursor: pointer;

			&--active {
				background: $neutral-100;
			}

			&--selected {
				background: $primary-50;
			}
		}

		&__name {
			flex: 1;
			min-width: 0;
			@include truncate;
		}

		&__badge {
			@include badge;
			color: $neutral-700;
			background: $neutral-100;
		}

		&__check {
			@include flex-center;
			width: 1rem;
			height: 1rem;
			flex-shrink: 0;
			color: $primary-600;
		}

		&__link {
			display: flex;
			align-items: center;
			gap: $space-2;
			min-height: 2.5rem;
			margin-top: $space-1;
			padding: 0 $space-2;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $primary-600;
			text-decoration: none;
			border-top: 1px solid $neutral-200;
			border-radius: 0 0 $radius-lg $radius-lg;

			&:hover {
				background: $neutral-50;
			}
		}
	}
</style>
