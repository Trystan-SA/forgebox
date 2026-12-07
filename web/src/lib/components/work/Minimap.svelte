<script lang="ts">
	import type { Pan, Size } from '#lib/work/canvas';
	import type { Rect } from '#lib/work/layout';
	import { fitOf, hidden, panAt, toMini, worldOf, type Frame } from '#lib/work/minimap';

	interface Props {
		nodes: { rect: Rect; on: boolean }[];
		viewport: Frame;
		view: Size;
		onpan: (pan: Pan) => void;
	}

	let { nodes, viewport, view, onpan }: Props = $props();

	const BOX: Size = { width: 176, height: 112 };

	let dragging = false;

	const rects = $derived(nodes.map((n) => n.rect));
	const world = $derived(worldOf(rects, viewport));
	const fit = $derived(fitOf(world, BOX));
	const off = $derived(hidden(rects, viewport));
	const frame = $derived(toMini(viewport, fit));

	function at(event: PointerEvent): Pan {
		const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
		return panAt({ x: event.clientX - box.left, y: event.clientY - box.top }, fit, view, rects);
	}

	function pointerdown(event: PointerEvent) {
		if (event.button !== 0) return;
		event.stopPropagation();
		dragging = true;
		(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
		onpan(at(event));
	}

	function pointermove(event: PointerEvent) {
		if (dragging) onpan(at(event));
	}

	function pointerup(event: PointerEvent) {
		dragging = false;
		const target = event.currentTarget as HTMLElement;
		if (target.hasPointerCapture(event.pointerId)) target.releasePointerCapture(event.pointerId);
	}
</script>

<div class="map" data-node>
	<div
		class="map__box"
		style="width: {BOX.width}px; height: {BOX.height}px"
		role="presentation"
		onpointerdown={pointerdown}
		onpointermove={pointermove}
		onpointerup={pointerup}
		onpointercancel={pointerup}
	>
		<svg width={BOX.width} height={BOX.height} aria-hidden="true">
			{#each nodes as node, index (index)}
				{@const mini = toMini({ x: node.rect.x, y: node.rect.y, w: node.rect.w, h: node.rect.h }, fit)}
				<rect
					class="map__node"
					class:map__node--on={node.on}
					x={mini.x}
					y={mini.y}
					width={Math.max(mini.w, 3)}
					height={Math.max(mini.h, 3)}
					rx="1.5"
				/>
			{/each}
			<rect class="map__view" x={frame.x} y={frame.y} width={frame.w} height={frame.h} rx="2" />
		</svg>
	</div>
	{#if off > 0}
		<p class="map__off">{off} off screen</p>
	{/if}
</div>

<style lang="scss">
	.map {
		position: absolute;
		right: $space-4;
		bottom: $space-4;
		display: flex;
		flex-direction: column;
		gap: $space-1;
		padding: $space-2;
		background: $neutral-0;
		border: 1px solid $neutral-200;
		border-radius: $radius-lg;
		box-shadow: $shadow-md;
		cursor: default;

		&__box {
			cursor: pointer;
			touch-action: none;
			background: $neutral-50;
			border-radius: $radius-md;

			svg { display: block; }
		}

		&__node {
			fill: $neutral-400;

			&--on { fill: $primary-600; }
		}

		&__view {
			fill: color-mix(in srgb, #{$primary-500} 12%, transparent);
			stroke: $primary-500;
			stroke-width: 1.5;
		}

		&__off {
			font-family: $font-mono;
			font-size: $text-xs;
			color: $neutral-600;
		}
	}
</style>
