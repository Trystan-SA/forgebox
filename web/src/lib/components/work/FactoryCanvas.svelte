<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { Automation } from '#lib/api/types';
	import {
		GRID,
		categoriesFor,
		choices,
		clampPan,
		keyDelta,
		marqueeBox,
		marqueeHits,
		panBy,
		placeAt,
		snapToGrid,
		wheelDelta,
		type Addition,
		type Box,
		type Origin,
		type Pan,
		type Pick
	} from '#lib/work/canvas';
	import { SIZE, clampSpot, type Bounds, type Rect, type Spot } from '#lib/work/layout';
	import Minimap from './Minimap.svelte';
	import type { Point } from '#lib/work/contextMenu';
	import NodeMenu from './NodeMenu.svelte';

	interface Props {
		addable: Automation[];
		onadd: (addition: Addition, lineId: string, origin: Origin | null, spot?: Spot) => void;
		bounds: Bounds;
		home: Spot;
		nodes: { key: string; rect: Rect; on: boolean }[];
		onclear: () => void;
		onmarquee: (picks: Pick[]) => void;
		onnode: (pick: Pick, at: Point) => void;
		onprepare: () => void;
		empty: boolean;
		children: Snippet;
		naming?: Snippet;
		onstart?: () => void;
		startDisabled?: boolean;
		starts?: boolean;
	}

	let {
		addable,
		onadd,
		onprepare,
		empty,
		bounds,
		home,
		nodes,
		onclear,
		onmarquee,
		onnode,
		children,
		naming,
		onstart,
		startDisabled = false,
		starts = true
	}: Props = $props();

	let view = $state<HTMLElement | null>(null);
	let viewWidth = $state(0);
	let viewHeight = $state(0);
	let pan = $state<Pan>({ x: 0, y: 0 });
	let dragging = $state(false);
	let menuAt = $state<Point | null>(null);
	let menuLine = $state('');
	let menuOrigin = $state<Origin | null>(null);
	let menuAnchor = $state<Point | null>(null);
	let last: Point | null = null;
	let travel = 0;
	let anchor: Pan | null = null;
	let box = $state<Box | null>(null);

	const moved = $derived(pan.x !== home.x || pan.y !== home.y);
	const categories = $derived(menuOrigin ? categoriesFor(menuOrigin.from.kind, menuOrigin.side) : null);
	const options = $derived(
		categories ? choices(addable).filter((c) => categories.includes(c.group)) : choices(addable)
	);
	const viewport = $derived({ x: -pan.x, y: -pan.y, w: viewWidth, h: viewHeight });

	function jump(next: Pan) {
		pan = clampPan(next, bounds.size, { width: viewWidth, height: viewHeight }, bounds.origin);
	}

	$effect(() => {
		if (empty) pan = { ...home };
	});

	function move(dx: number, dy: number) {
		if (empty) return;
		pan = panBy(
			pan,
			dx,
			dy,
			bounds.size,
			{ width: viewWidth, height: viewHeight },
			bounds.origin
		);
	}

	$effect(() => {
		const el = view;
		if (!el) return;
		const onwheel = (event: WheelEvent) => {
			event.preventDefault();
			const delta = wheelDelta(event);
			move(delta.x, delta.y);
		};
		el.addEventListener('wheel', onwheel, { passive: false });
		el.addEventListener('pointerdown', pointerdown);
		el.addEventListener('pointermove', pointermove);
		el.addEventListener('pointerup', pointerup);
		el.addEventListener('pointercancel', pointerup);
		el.addEventListener('keydown', keydown);
		el.addEventListener('contextmenu', contextmenu);
		return () => {
			el.removeEventListener('wheel', onwheel);
			el.removeEventListener('pointerdown', pointerdown);
			el.removeEventListener('pointermove', pointermove);
			el.removeEventListener('pointerup', pointerup);
			el.removeEventListener('pointercancel', pointerup);
			el.removeEventListener('keydown', keydown);
			el.removeEventListener('contextmenu', contextmenu);
		};
	});

	function onBackground(target: EventTarget | null): boolean {
		return !(target as HTMLElement).closest('button, input, select, a, [data-node]');
	}

	function pointerdown(event: PointerEvent) {
		if (empty || event.button !== 0 || !onBackground(event.target)) return;
		view?.setPointerCapture(event.pointerId);
		if (event.shiftKey) {
			anchor = local(event);
			box = marqueeBox(anchor, anchor);
			return;
		}
		last = { x: event.clientX, y: event.clientY };
		travel = 0;
		dragging = true;
	}

	function local(event: PointerEvent): Pan {
		const rect = view?.getBoundingClientRect();
		return { x: event.clientX - (rect?.left ?? 0), y: event.clientY - (rect?.top ?? 0) };
	}

	function pointermove(event: PointerEvent) {
		if (anchor) {
			box = marqueeBox(anchor, local(event));
			return;
		}
		if (!dragging || !last) return;
		travel += Math.abs(event.clientX - last.x) + Math.abs(event.clientY - last.y);
		move(event.clientX - last.x, event.clientY - last.y);
		last = { x: event.clientX, y: event.clientY };
	}

	function pointerup(event: PointerEvent) {
		if (anchor && box) {
			onmarquee(marqueeHits(nodes, pan, box));
		} else if (dragging && travel < 4) {
			onclear();
		}
		anchor = null;
		box = null;
		dragging = false;
		last = null;
		if (view?.hasPointerCapture(event.pointerId)) view.releasePointerCapture(event.pointerId);
	}

	function keydown(event: KeyboardEvent) {
		if (event.target !== view) return;
		const delta = keyDelta(event.key);
		if (!delta) return;
		event.preventDefault();
		move(delta.x, delta.y);
	}

	export function openAt(at: Point, lineId = '', origin: Origin | null = null, anchored = false) {
		onprepare();
		menuLine = lineId;
		menuOrigin = origin;
		menuAnchor = anchored ? at : null;
		menuAt = at;
	}

	function spotFor(addition: Addition): Spot | undefined {
		if (menuOrigin) return undefined;
		const rect = view?.getBoundingClientRect();
		if (!rect) return undefined;
		const point = menuAnchor
			? { x: menuAnchor.x - rect.left, y: menuAnchor.y - rect.top }
			: { x: viewWidth / 2, y: viewHeight / 2 };
		const kind = addition.kind === 'entry' ? 'entry' : addition.kind === 'exit' ? 'exit' : 'line';
		return clampSpot(snapToGrid(placeAt(point, pan, SIZE[kind])));
	}

	function openMenu(event: MouseEvent) {
		event.stopPropagation();
		const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
		openAt({ x: box.left, y: box.bottom + 4 });
	}

	function contextmenu(event: MouseEvent) {
		if ((event.target as HTMLElement).closest('input, [data-link]')) return;
		event.preventDefault();
		event.stopPropagation();
		const target = (event.target as HTMLElement).closest<HTMLElement>('.item[data-kind]');
		if (target) {
			onnode(
				{ kind: target.dataset.kind as Pick['kind'], id: target.dataset.id ?? '' },
				{ x: event.clientX, y: event.clientY }
			);
			return;
		}
		const line = (event.target as HTMLElement).closest<HTMLElement>('[data-line]');
		openAt({ x: event.clientX, y: event.clientY }, line?.dataset.line ?? '', null, true);
	}
</script>

<div
	class="canvas"
	class:canvas--dragging={dragging}
	class:canvas--still={empty}
	role="application"
	aria-label="Factory canvas"
	tabindex="0"
	bind:this={view}
	bind:clientWidth={viewWidth}
	bind:clientHeight={viewHeight}
	style="--x: {pan.x}px; --y: {pan.y}px; --grid: {GRID}px"
>
	<div class="canvas__content">
		{@render children()}
	</div>

	{#if empty && starts}
		<div class="canvas__empty" data-node>
			<h2>Empty factory</h2>
			{#if naming}
				<div class="canvas__naming">{@render naming()}</div>
			{/if}
			<ul class="canvas__starts">
				<li>
					<button type="button" class="canvas__start" disabled>
						<svg class="canvas__art" viewBox="0 0 48 48" fill="none" aria-hidden="true">
							<rect x="6" y="9" width="36" height="26" rx="6" class="art-fill" />
							<path d="M16 35l-4 6 10-6" class="art-line" />
							<path d="M24 14l1.8 4.2L30 20l-4.2 1.8L24 26l-1.8-4.2L18 20l4.2-1.8z" class="art-accent" />
							<circle cx="33" cy="17" r="1.6" class="art-accent" />
						</svg>
						<span class="canvas__start-text">
							<span class="canvas__start-title">Ask AI to build it</span>
							<span class="canvas__start-note">Not available yet</span>
						</span>
					</button>
				</li>
				<li>
					<button type="button" class="canvas__start" disabled>
						<svg class="canvas__art" viewBox="0 0 48 48" fill="none" aria-hidden="true">
							<rect x="8" y="8" width="32" height="32" rx="5" class="art-fill" />
							<path d="M8 18h32M20 18v22" class="art-line" />
							<rect x="24" y="23" width="12" height="4" rx="1.5" class="art-accent" />
							<rect x="24" y="30" width="8" height="4" rx="1.5" class="art-accent" />
						</svg>
						<span class="canvas__start-text">
							<span class="canvas__start-title">Start from a template</span>
							<span class="canvas__start-note">Not available yet</span>
						</span>
					</button>
				</li>
				<li>
					<button type="button" class="canvas__start canvas__start--primary" disabled={startDisabled} onclick={onstart ?? openMenu}>
						<svg class="canvas__art" viewBox="0 0 48 48" fill="none" aria-hidden="true">
							<rect x="6" y="17" width="22" height="14" rx="4" class="art-fill" />
							<path d="M28 24h6" class="art-line" />
							<circle cx="38" cy="24" r="8" class="art-accent-fill" />
							<path d="M38 20v8M34 24h8" class="art-plus" />
						</svg>
						<span class="canvas__start-text">
							<span class="canvas__start-title">Add a node</span>
							<span class="canvas__start-note">An input, an agent or an output</span>
						</span>
					</button>
				</li>
			</ul>
		</div>
	{/if}

	{#if box}
		<div
			class="canvas__marquee"
			style="left: {box.x}px; top: {box.y}px; width: {box.w}px; height: {box.h}px"
		></div>
	{/if}

	{#if !empty && nodes.length > 0}
		<Minimap {nodes} {viewport} view={{ width: viewWidth, height: viewHeight }} onpan={jump} />
	{/if}

	{#if moved}
		<button type="button" class="canvas__recenter" onclick={() => (pan = { ...home })}>
			Recenter
		</button>
	{/if}
</div>

{#if menuAt}
	<NodeMenu at={menuAt} choices={options} onpick={(addition) => onadd(addition, menuLine, menuOrigin, spotFor(addition))} onclose={() => (menuAt = null)} />
{/if}

<style lang="scss">
	.canvas {
		position: relative;
		flex: 1 1 auto;
		min-height: 24rem;
		overflow: hidden;
		cursor: grab;
		touch-action: none;
		user-select: none;
		background-color: $neutral-50;
		background-image:
			linear-gradient(to right, color-mix(in srgb, #{$neutral-200} 50%, #{$neutral-100}) 1px, transparent 1px),
			linear-gradient(to bottom, color-mix(in srgb, #{$neutral-200} 50%, #{$neutral-100}) 1px, transparent 1px);
		background-size: var(--grid) var(--grid);
		background-position: var(--x) var(--y);

		&--dragging { cursor: grabbing; }

		&--still { cursor: default; }

		&__marquee {
			position: absolute;
			pointer-events: none;
			background: color-mix(in srgb, #{$primary-500} 10%, transparent);
			border: 1px dashed $primary-500;
			border-radius: $radius-sm;
		}

		&:focus-visible {
			outline: 2px solid $primary-500;
			outline-offset: -2px;
		}

		&__content {
			position: absolute;
			top: 0;
			left: 0;
			width: max-content;
			transform: translate(var(--x), var(--y));
		}

		:global(input) { user-select: text; }

		&__empty {
			@include card;
			position: absolute;
			top: 50%;
			left: 50%;
			display: flex;
			flex-direction: column;
			align-items: center;
			gap: $space-4;
			width: min(26rem, calc(100% - #{$space-8}));
			padding: $space-6;
			background: $neutral-0;
			border: 2px dashed $neutral-300;
			box-shadow: none;
			transform: translate(-50%, -50%);
			cursor: default;

			h2 {
				font-size: $text-lg;
				font-weight: $font-semibold;
				color: $neutral-900;
			}
		}

		&__naming {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			width: 100%;

			:global(label) {
				font-size: $text-sm;
				font-weight: $font-medium;
				color: $neutral-700;
			}

			:global(input) {
				@include input-base;
			}
		}

		&__starts {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			width: 100%;
			margin: 0;
			padding: 0;
			list-style: none;
		}

		&__start {
			display: flex;
			align-items: center;
			gap: $space-4;
			width: 100%;
			padding: $space-3 $space-4;
			text-align: left;
			background: $neutral-0;
			border: 1px solid $neutral-200;
			border-radius: $radius-lg;
			cursor: pointer;
			transition: border-color $transition-fast, background $transition-fast;

			&:hover:not(:disabled) {
				background: $primary-50;
				border-color: $primary-300;
			}

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&:disabled {
				cursor: not-allowed;
				opacity: 0.6;
			}

			&--primary { border-color: $primary-500; }
		}

		&__art {
			flex: 0 0 auto;
			width: 3rem;
			height: 3rem;

			:global(.art-fill) { fill: $neutral-100; stroke: $neutral-400; stroke-width: 1.5; }
			:global(.art-line) { stroke: $neutral-400; stroke-width: 1.5; stroke-linecap: round; stroke-linejoin: round; }
			:global(.art-accent) { fill: $primary-500; stroke: $primary-500; stroke-width: 1; stroke-linejoin: round; }
			:global(.art-accent-fill) { fill: $primary-600; }
			:global(.art-plus) { stroke: $neutral-0; stroke-width: 2; stroke-linecap: round; }
		}

		&__start-text {
			display: flex;
			flex-direction: column;
			gap: 2px;
			min-width: 0;
		}

		&__start-title {
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-900;
		}

		&__start-note {
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__recenter {
			@include btn;
			position: absolute;
			right: $space-3;
			top: $space-3;
			color: $neutral-700;
			background: $neutral-0;
			border: 1px solid $neutral-300;
			box-shadow: $shadow-sm;

			&:hover:not(:disabled) { background: $neutral-100; }
		}
	}
</style>
