<script lang="ts">
	import type { UnitRun } from '#lib/api/types';
	import { placeBubble } from '#lib/work/bubble';
	import { costExplanation, costLabel } from '#lib/work/run';

	let { run }: { run: UnitRun } = $props();

	const id = $props.id();
	const why = $derived(costExplanation(run));

	let trigger = $state<HTMLButtonElement>();
	let bubble = $state<HTMLDivElement>();
	let open = $state(false);
	let at = $state({ left: 0, top: 0 });

	function show() {
		if (!trigger || !bubble) return;
		bubble.showPopover();
		at = placeBubble(trigger.getBoundingClientRect(), bubble.getBoundingClientRect(), {
			width: window.innerWidth,
			height: window.innerHeight
		});
		open = true;
	}

	function hide() {
		bubble?.hidePopover();
		open = false;
	}

	function keydown(event: KeyboardEvent) {
		if (event.key !== 'Escape' || !open) return;
		event.stopPropagation();
		hide();
	}
</script>

<svelte:window onscrollcapture={hide} onresize={hide} />

{#if why}
	<span class="cost" role="presentation" onpointerenter={show} onpointerleave={hide}>
		<button type="button" class="cost__trigger" aria-describedby={id} bind:this={trigger} onfocus={show} onblur={hide} onclick={show} onkeydown={keydown}>
			{costLabel(run)}
		</button>
		<div {id} role="tooltip" popover="manual" class="cost__bubble" style:left="{at.left}px" style:top="{at.top}px" bind:this={bubble}>
			<p>{why.note}</p>
			<dl class="cost__tokens">
				{#each why.rows as row (row.label)}
					<dt>{row.label}</dt>
					<dd>{row.value}</dd>
				{/each}
			</dl>
		</div>
	</span>
{/if}

<style lang="scss">
	.cost {
		&__trigger {
			padding: 0;
			font: inherit;
			color: inherit;
			background: none;
			border: 0;
			text-decoration: underline dotted $neutral-500;
			text-underline-offset: 3px;
			cursor: help;

			&:hover { text-decoration-color: $neutral-900; }
			&:focus-visible { outline: 2px solid $primary-500; outline-offset: 2px; }
		}

		&__bubble {
			position: fixed;
			inset: auto;
			width: max-content;
			max-width: min(18rem, calc(100vw - #{$space-4}));
			margin: 0;
			padding: $space-3;
			font-size: $text-xs;
			font-weight: $font-normal;
			line-height: 1.5;
			color: $neutral-700;
			background: $neutral-0;
			border: 1px solid $neutral-300;
			border-radius: $radius-lg;
			box-shadow: $shadow-md;
		}

		&__tokens {
			display: grid;
			grid-template-columns: auto auto;
			justify-content: space-between;
			gap: $space-1 $space-4;
			margin: $space-2 0 0;
			padding-top: $space-2;
			border-top: 1px solid $neutral-200;

			dt { font-size: inherit; color: $neutral-500; }
			dd { margin: 0; text-align: right; font-variant-numeric: tabular-nums; color: $neutral-900; }
		}
	}
</style>
