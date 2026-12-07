<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { menuPosition, type Point } from '#lib/work/contextMenu';
	import { moveIndex } from '#lib/work/picker';

	export interface MenuItem {
		label: string;
		group?: string;
		danger?: boolean;
		onselect: () => void;
	}

	interface Props {
		at: Point;
		items: MenuItem[];
		label: string;
		onclose: () => void;
	}

	let { at, items, label, onclose }: Props = $props();

	let menu = $state<HTMLElement | null>(null);
	let buttons = $state<HTMLButtonElement[]>([]);
	let position = $state<Point>({ x: 0, y: 0 });

	onMount(async () => {
		await tick();
		position = menuPosition(
			at,
			{ width: menu?.offsetWidth ?? 0, height: menu?.offsetHeight ?? 0 },
			{ width: window.innerWidth, height: window.innerHeight }
		);
		buttons[0]?.focus();
	});

	function choose(item: MenuItem) {
		onclose();
		item.onselect();
	}

	function onkeydown(event: KeyboardEvent) {
		if (event.key === 'Escape') {
			onclose();
			return;
		}
		if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return;
		event.preventDefault();
		const current = buttons.findIndex((b) => b === document.activeElement);
		buttons[moveIndex(Math.max(0, current), event.key, buttons.length)]?.focus();
	}

	function outside(event: Event) {
		if (menu && !menu.contains(event.target as Node)) onclose();
	}
</script>

<svelte:window
	onclick={outside}
	oncontextmenu={outside}
	onscroll={onclose}
	onresize={onclose}
	onblur={onclose}
	{onkeydown}
/>

<ul
	class="context"
	role="menu"
	aria-label={label}
	bind:this={menu}
	style="left: {position.x}px; top: {position.y}px"
>
	{#each items as item, index (`${item.group ?? ''}/${item.label}`)}
		{#if item.group && item.group !== items[index - 1]?.group}
			<li role="presentation" class="context__group">{item.group}</li>
		{/if}
		<li role="none">
			<button
				bind:this={buttons[index]}
				type="button"
				role="menuitem"
				class="context__item"
				class:context__item--danger={item.danger}
				onclick={() => choose(item)}
			>
				{item.label}
			</button>
		</li>
	{/each}
</ul>

<style lang="scss">
	.context {
		position: fixed;
		z-index: 40;
		min-width: 11rem;
		margin: 0;
		padding: $space-1;
		list-style: none;
		background: $neutral-0;
		border: 1px solid $neutral-200;
		border-radius: $radius-xl;
		box-shadow: $shadow-lg;

		&__group {
			padding: $space-2 $space-3 $space-1;
			font-family: $font-mono;
			font-size: $text-xs;
			color: $neutral-500;
			text-transform: uppercase;
			letter-spacing: 0.05em;

			&:not(:first-child) {
				margin-top: $space-1;
				border-top: 1px solid $neutral-100;
			}
		}

		&__item {
			display: flex;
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

			&--danger { color: $error-600; }
			&--danger:hover { background: $error-50; }
		}
	}
</style>
