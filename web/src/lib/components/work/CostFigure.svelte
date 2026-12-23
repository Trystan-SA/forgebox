<script lang="ts">
	import type { UnitRun } from '#lib/api/types';
	import { placeBubble } from '#lib/work/bubble';
	import { apiPrice, costNote } from '#lib/work/run';

	let { run }: { run: UnitRun } = $props();

	const LINGER = 200;

	const id = $props.id();
	const price = $derived(apiPrice(run));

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

	let leaving: ReturnType<typeof setTimeout> | undefined;
	let hovered = false;

	function enter() {
		clearTimeout(leaving);
		hovered = true;
		if (!open) show();
	}

	function leave() {
		hovered = false;
		leaving = setTimeout(hide, LINGER);
	}

	function blur() {
		if (!hovered) hide();
	}

	$effect(() => () => clearTimeout(leaving));

	function hide() {
		clearTimeout(leaving);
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

<span class="cost" class:cost--unbilled={!price.billed} role="presentation" onpointerenter={enter} onpointerleave={leave}>
		<button type="button" class="cost__trigger" aria-describedby={id} bind:this={trigger} onfocus={show} onblur={blur} onclick={show} onkeydown={keydown}>
			{price.label}
		</button>
		<div {id} role="tooltip" popover="manual" class="cost__bubble" style:left="{at.left}px" style:top="{at.top}px" bind:this={bubble}>
			<p>{costNote(run)}</p>
		</div>
	</span>

<style lang="scss">
	.cost {
		&--unbilled { color: $neutral-500; }

		&__trigger {
			text-align: left;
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

	}
</style>
