<script lang="ts">
	import { tick } from 'svelte';
	import type { WorkbenchKind, WorkbenchTerminalKind } from '#lib/api/types';
	import { moveIndex } from '#lib/work/picker';
	import { kindLabel } from '#lib/work/terminals';

	interface Props {
		kinds: WorkbenchKind[];
		label: string;
		onpick: (kind: WorkbenchTerminalKind) => void;
	}

	let { kinds, label, onpick }: Props = $props();

	let open = $state(false);
	let root = $state<HTMLElement | null>(null);
	let trigger = $state<HTMLButtonElement | null>(null);
	let items = $state<HTMLButtonElement[]>([]);

	async function show() {
		open = true;
		await tick();
		items[0]?.focus();
	}

	function close(refocus: boolean) {
		open = false;
		if (refocus) trigger?.focus();
	}

	function pick(kind: WorkbenchTerminalKind) {
		close(true);
		onpick(kind);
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

<div class="kinds" bind:this={root} {onkeydown} role="presentation">
	<button
		bind:this={trigger}
		type="button"
		class="kinds__button"
		aria-haspopup="menu"
		aria-expanded={open}
		aria-label={label}
		title={label}
		onclick={() => (open ? close(false) : show())}
	>
		<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
			<path d="M12 5v14M5 12h14" />
		</svg>
	</button>

	{#if open}
		<ul class="kinds__menu" role="menu" aria-label={label}>
			{#each kinds as offered, index (offered.kind)}
				<li role="none">
					<button
						bind:this={items[index]}
						type="button"
						role="menuitem"
						class="kinds__item"
						onclick={() => pick(offered.kind)}
					>
						<span>{kindLabel(offered.kind)}</span>
						{#if !offered.connected}
							<span class="kinds__badge">Not connected</span>
						{/if}
					</button>
				</li>
			{/each}
		</ul>
	{/if}
</div>

<style lang="scss">
	.kinds {
		position: relative;
		flex-shrink: 0;

		&__button {
			@include flex-center;
			width: 2rem;
			height: 2rem;
			padding: 0;
			color: $neutral-600;
			background: transparent;
			border: 0;
			border-radius: $radius-md;
			cursor: pointer;
			transition: background $transition-fast, color $transition-fast;

			svg { width: 1.125rem; height: 1.125rem; }

			&:hover,
			&[aria-expanded='true'] {
				color: $primary-700;
				background: $neutral-200;
			}

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}
		}

		&__menu {
			position: absolute;
			top: calc(100% + #{$space-1});
			right: 0;
			z-index: 20;
			min-width: 13rem;
			margin: 0;
			padding: $space-1;
			list-style: none;
			background: $neutral-0;
			border: 1px solid $neutral-200;
			border-radius: $radius-xl;
			box-shadow: $shadow-lg;
		}

		&__badge {
			margin-left: auto;
			padding: 0 $space-2;
			font-size: $text-xs;
			font-weight: $font-medium;
			color: $warning-700;
			background: $warning-50;
			border: 1px solid $warning-100;
			border-radius: 9999px;
			white-space: nowrap;
		}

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

			&:hover { background: $neutral-100; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: -2px;
			}
		}
	}
</style>
