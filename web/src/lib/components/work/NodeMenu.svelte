<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { menuPosition, type Point } from '#lib/work/contextMenu';
	import { search, sections, type Addition, type Choice } from '#lib/work/canvas';
	import { ICONS, iconKey, type IconKey } from '#lib/work/icons';

	interface Props {
		at: Point;
		choices: Choice[];
		onpick: (addition: Addition) => void;
		onclose: () => void;
	}

	let { at, choices, onpick, onclose }: Props = $props();

	const WIDTH = 224;

	let menu = $state<HTMLElement | null>(null);
	let field = $state<HTMLInputElement | null>(null);
	let query = $state('');
	let open = $state<string | null>(null);
	let position = $state<Point>({ x: -9999, y: -9999 });

	const groups = $derived(sections(choices));
	const single = $derived(groups.length === 1);
	const found = $derived(single && query.trim() === '' ? choices : search(choices, query));
	const flipped = $derived(position.x + WIDTH * 2 + 16 > window.innerWidth);
	const raised = $derived(position.y > window.innerHeight / 2);

	onMount(async () => {
		await tick();
		position = menuPosition(
			at,
			{ width: menu?.offsetWidth ?? WIDTH, height: menu?.offsetHeight ?? 0 },
			{ width: window.innerWidth, height: window.innerHeight }
		);
		field?.focus();
	});

	function pick(choice: Choice) {
		onclose();
		onpick(choice.addition);
	}

	function outside(event: Event) {
		if (menu && !menu.contains(event.target as Node)) onclose();
	}

	function focusables(scope: ParentNode | null): HTMLElement[] {
		return Array.from(scope?.querySelectorAll<HTMLElement>('input, [role=menuitem]') ?? []);
	}

	function onkeydown(event: KeyboardEvent) {
		if (event.key === 'Escape') {
			event.preventDefault();
			if (open && !query) {
				const row = menu?.querySelector<HTMLElement>(`[data-group="${open}"]`);
				open = null;
				row?.focus();
			} else {
				onclose();
			}
			return;
		}
		const target = event.target as HTMLElement;
		const inSub = target.closest('[data-sub]') !== null;
		if (event.key === 'ArrowRight' && target.dataset.group) {
			event.preventDefault();
			open = target.dataset.group;
			void tick().then(() => focusables(menu?.querySelector('[data-sub]') ?? null)[0]?.focus());
			return;
		}
		if (event.key === 'ArrowLeft' && inSub) {
			event.preventDefault();
			const row = menu?.querySelector<HTMLElement>(`[data-group="${open}"]`);
			open = null;
			row?.focus();
			return;
		}
		if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
		event.preventDefault();
		const scope = inSub ? (target.closest('[data-sub]') as HTMLElement) : menu?.querySelector('[data-main]') ?? null;
		const items = inSub ? focusables(scope) : focusables(menu?.querySelector('[data-main]') ?? null);
		const at = items.indexOf(target);
		const next = event.key === 'ArrowDown' ? at + 1 : at - 1;
		items[(next + items.length) % items.length]?.focus();
	}
</script>

{#snippet icon(key: IconKey)}
	<svg class="nodes__icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
		<path d={ICONS[key]} />
	</svg>
{/snippet}

<svelte:window onclick={outside} oncontextmenu={outside} onblur={onclose} onresize={onclose} {onkeydown} />

<div
	class="nodes"
	class:nodes--flipped={flipped}
	class:nodes--raised={raised}
	role="presentation"
	bind:this={menu}
	style="left: {position.x}px; top: {position.y}px; width: {WIDTH}px"
>
	<div class="nodes__main" data-main>
		<input
			class="nodes__search"
			type="search"
			placeholder="Search a node"
			aria-label="Search a node"
			autocomplete="off"
			bind:this={field}
			bind:value={query}
		/>
		{#if query.trim() !== '' || single}
			{#if found.length === 0}
				<p class="nodes__none">No node found</p>
			{:else}
				<ul class="nodes__list" role="menu" aria-label="Nodes found">
					{#each found as choice (`${choice.group}/${choice.label}`)}
						<li role="none">
							<button type="button" role="menuitem" class="nodes__item" onclick={() => pick(choice)}>
								{@render icon(iconKey(choice.addition))}
								<span class="nodes__label">{choice.label}</span>
								{#if !single}
									<span class="nodes__tag">{choice.group}</span>
								{/if}
							</button>
						</li>
					{/each}
				</ul>
			{/if}
		{:else}
			<ul class="nodes__list" role="menu" aria-label="Add a node">
				{#each groups as group (group.name)}
					<li role="none" class="nodes__group" onmouseenter={() => (open = group.name)}>
						<button
							type="button"
							role="menuitem"
							class="nodes__item"
							class:nodes__item--open={open === group.name}
							data-group={group.name}
							aria-haspopup="menu"
							aria-expanded={open === group.name}
							onclick={() => (open = open === group.name ? null : group.name)}
							onfocus={() => (open = group.name)}
						>
							{@render icon(group.name)}
							<span class="nodes__label">{group.name}</span>
							<svg class="nodes__chevron" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
								<path d="M9 6l6 6-6 6" />
							</svg>
						</button>
						{#if open === group.name}
							<ul class="nodes__sub" role="menu" aria-label={group.name} data-sub>
								{#each group.items as choice (choice.label)}
									<li role="none">
										<button type="button" role="menuitem" class="nodes__item" onclick={() => pick(choice)}>
											{@render icon(iconKey(choice.addition))}
											<span class="nodes__label">{choice.label}</span>
										</button>
									</li>
								{/each}
							</ul>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
	</div>
</div>

<style lang="scss">
	.nodes {
		position: fixed;
		z-index: 40;
		padding: $space-1;
		background: $neutral-0;
		border: 1px solid $neutral-200;
		border-radius: $radius-xl;
		box-shadow: $shadow-lg;

		&__search {
			@include input-base;
			margin-bottom: $space-1;
		}

		&__list {
			margin: 0;
			padding: 0;
			list-style: none;
		}

		&__none {
			padding: $space-2 $space-3;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__group { position: relative; }

		&__item {
			display: flex;
			align-items: center;
			gap: $space-3;
			width: 100%;
			padding: $space-2 $space-3;
			font-size: $text-sm;
			color: $neutral-700;
			text-align: left;
			background: none;
			border: 0;
			border-radius: $radius-lg;
			cursor: pointer;

			&:hover,
			&--open { background: $neutral-100; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: -2px;
			}
		}

		&__icon {
			flex: 0 0 auto;
			width: 1.125rem;
			height: 1.125rem;
			color: $neutral-500;
		}

		&__label {
			flex: 1 1 auto;
			min-width: 0;
		}

		&__chevron {
			flex: 0 0 auto;
			width: 0.875rem;
			height: 0.875rem;
			color: $neutral-400;
		}

		&__tag {
			font-family: $font-mono;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__sub {
			position: absolute;
			top: -$space-1;
			left: calc(100% + 2px);
			width: 100%;
			margin: 0;
			padding: $space-1;
			list-style: none;
			background: $neutral-0;
			border: 1px solid $neutral-200;
			border-radius: $radius-xl;
			box-shadow: $shadow-lg;
		}

		&--raised &__sub {
			top: auto;
			bottom: -$space-1;
		}

		&--flipped &__sub {
			left: auto;
			right: calc(100% + 2px);
		}
	}
</style>
