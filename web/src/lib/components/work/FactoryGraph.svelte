<script lang="ts">
	import { isWorking, stateLabel, type Station } from '#lib/work/units';
	import { prefersReducedMotion } from '#lib/work/motion';
	import { flying } from '#lib/work/flight';
	import {
		BOX,
		boxSpot,
		movesOf,
		nodeHeight,
		placesOf,
		routeOf,
		travelFrames,
		travelMs,
		waypoints,
		type Place
	} from '#lib/work/travel';
	import { count } from '#lib/skills/line';
	import type { FactoryEntry, FactoryExit, HarnessInfo, HarnessKind } from '#lib/api/types';
	import { agentOf } from '#lib/work/agent';
	import { MAX_ENTRY_NAME, kindLabel } from '#lib/work/draft';
	import { HARNESS_ICONS, ICONS, type IconKey } from '#lib/work/icons';
	import { GRID, canLink, categoriesFor, samePick, snapToGrid, type Origin, type Pick, type Side } from '#lib/work/canvas';
	import { edgesOf, flowOf, reasonLabel, type Edge } from '#lib/work/flow';
	import { relinkable, removesLink, type LinkEnd } from '#lib/work/draft';
	import { untrack } from 'svelte';
	import {
		SIZE,
		clampSpot,
		extent,
		keyOf,
		linkPath,
		pathBetween,
		portOf,
		rectOf,
		type NodeKind,
		type Spot
	} from '#lib/work/layout';

	interface Props {
		factoryId: string;
		entries: FactoryEntry[];
		exits: FactoryExit[];
		stations: Station[];
		harnesses: HarnessInfo[];
		spots: Record<string, Spot>;
		selection: Pick[];
		onpick: (pick: Pick, additive: boolean) => void;
		onmove: (pick: Pick, spot: Spot) => void;
		onconnect: (a: Pick, b: Pick) => void;
		onunlink: (edge: Edge) => void;
		onlinkmenu: (edge: Edge, at: Spot) => void;
		onrelink: (edge: Edge, end: LinkEnd, drop: Pick | null) => void;
		onextend: (origin: Origin, client: Spot) => void;
		onrename: (pick: Pick, name: string) => void;
		selected: string | null;
		onselect: (id: string) => void;
	}

	let {
		factoryId,
		entries,
		exits,
		stations,
		harnesses,
		spots,
		selection,
		onpick,
		onmove,
		onconnect,
		onunlink,
		onlinkmenu,
		onrelink,
		onextend,
		onrename,
		selected,
		onselect
	}: Props = $props();

	const STEP = GRID;
	const THRESHOLD = 4;

	let drag = $state<{ key: string; spot: Spot } | null>(null);
	let origin: { x: number; y: number; spot: Spot; pointer: number } | null = null;
	let moved = false;
	let root = $state<HTMLElement | null>(null);
	let relinking = $state<{ edge: Edge; end: LinkEnd; to: Spot; over: boolean; travel: number } | null>(null);
	let grab = $state(false);
	let hovered = $state<string | null>(null);
	let hoverAt = $state<Spot>({ x: 0, y: 0 });
	let linking = $state<{ from: Pick; side: Side; to: Spot } | null>(null);
	let renaming = $state<{ pick: Pick; value: string; was: string } | null>(null);

	function beginRename(event: MouseEvent, kind: NodeKind, id: string, name: string, allowed = true) {
		if (!allowed || !(event.target instanceof Element) || !event.target.closest('.node__name')) return;
		event.preventDefault();
		event.stopPropagation();
		renaming = { pick: { kind, id }, value: name, was: name };
	}

	function commitRename() {
		const current = renaming;
		renaming = null;
		if (!current) return;
		const name = current.value.trim();
		if (name !== '' && name !== current.was) onrename(current.pick, name);
	}

	function renameKey(event: KeyboardEvent) {
		event.stopPropagation();
		if (event.key === 'Enter') {
			event.preventDefault();
			commitRename();
		} else if (event.key === 'Escape') {
			event.preventDefault();
			renaming = null;
		}
	}

	function focusSelect(input: HTMLInputElement) {
		input.focus();
		input.select();
	}

	const nodes = $derived(stations.map((s) => ({ id: s.id, router: s.router, next: s.next })));
	const flow = $derived(flowOf(entries, exits, nodes));
	const live = $derived(drag ? { ...spots, [drag.key]: drag.spot } : spots);
	const size = $derived(extent(live));
	const places = $derived(placesOf(stations));
	const boxes = $derived(
		stations
			.flatMap((s) => s.units)
			.sort((a, b) => a.id.localeCompare(b.id))
			.map((unit) => ({ unit, at: boxSpot(spotOf('line', places[unit.id].line), places[unit.id].rank) }))
	);

	const elements: Record<string, HTMLElement> = {};
	let pictured: { factory: string; places: Record<string, Place> } | null = null;

	function tracked(element: HTMLElement, id: string) {
		elements[id] = element;
		flying(element, id);
		return { destroy: () => delete elements[id] };
	}

	$effect(() => {
		const factory = factoryId;
		const after = places;
		untrack(() => {
			const before = pictured?.factory === factory ? pictured.places : null;
			pictured = { factory, places: after };
			if (prefersReducedMotion()) return;
			for (const move of movesOf(before, after)) travel(move.id, move.from, move.to, before?.[move.id]);
		});
	});

	function travel(id: string, from: string | null, to: string, was: Place | undefined) {
		const element = elements[id];
		if (!element) return;
		if ('flying' in element.dataset) {
			delete element.dataset.flying;
			return;
		}
		const route = routeOf(entries, nodes, from, to);
		if (route.length === 0) return;
		const end = boxSpot(spotOf('line', to), places[id].rank);
		const start = was ? boxSpot(spotOf('line', was.line), was.rank) : null;
		const frames = travelFrames(waypoints(route, live, start, end), end);
		element.animate(
			frames.map((frame) => ({ ...frame, zIndex: 4 })),
			{ duration: travelMs(route.length), easing: 'ease-in-out' }
		);
	}

	function spotOf(kind: NodeKind, id: string): Spot {
		return live[keyOf(kind, id)] ?? { x: 0, y: 0 };
	}

	function rect(kind: NodeKind, id: string) {
		return rectOf(kind, spotOf(kind, id));
	}

	const links = $derived(
		edgesOf(entries, exits, nodes).map((edge) => {
			const from = rect(edge.from.kind, edge.from.id);
			const to = rect(edge.to.kind, edge.to.id);
			return {
				key: edge.key,
				edge,
				d: linkPath(from, to),
				kind: edge.type,
				label: edge.label,
				cut: removesLink(edge) ? edge : null,
				x: (from.x + from.w + to.x) / 2,
				y: (from.y + to.y + (from.h + to.h) / 2) / 2
			};
		})
	);

	const hits = $derived([...links].sort((a, b) => relinkable(a.edge).length - relinkable(b.edge).length));

	function enter(event: PointerEvent, key: string) {
		hovered = key;
		hoverAt = contentSpot(event);
	}

	function menu(event: MouseEvent, cut: Edge | null) {
		if (!cut) return;
		event.preventDefault();
		event.stopPropagation();
		hovered = null;
		onlinkmenu(cut, { x: event.clientX, y: event.clientY });
	}

	function unlink(event: MouseEvent, cut: Edge | null) {
		if (!event.altKey || !cut) return;
		event.stopPropagation();
		hovered = null;
		onunlink(cut);
	}

	function contentSpot(event: PointerEvent): Spot {
		const box = root?.getBoundingClientRect();
		return { x: event.clientX - (box?.left ?? 0), y: event.clientY - (box?.top ?? 0) };
	}

	function startLink(event: PointerEvent, kind: NodeKind, id: string, side: Side) {
		if (event.button !== 0) return;
		event.stopPropagation();
		(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
		linking = { from: { kind, id }, side, to: contentSpot(event) };
	}

	function moveLink(event: PointerEvent) {
		if (linking) linking = { ...linking, to: contentSpot(event) };
	}

	function endLink(event: PointerEvent) {
		if (!linking) return;
		const current = linking;
		linking = null;
		const holder = event.currentTarget as HTMLElement;
		if (holder.hasPointerCapture(event.pointerId)) holder.releasePointerCapture(event.pointerId);
		const under = document.elementFromPoint(event.clientX, event.clientY);
		const target = under?.closest<HTMLElement>('[data-kind]');
		if (target) {
			const kind = target.dataset.kind as NodeKind;
			const side = (target.dataset.port as Side | undefined) ?? (current.side === 'out' ? 'in' : 'out');
			if (canLink({ kind: current.from.kind, side: current.side }, { kind, side })) {
				const dropped: Pick = { kind, id: target.dataset.id ?? '' };
				if (kind === 'line' && current.from.kind === 'line' && current.side === 'in') onconnect(dropped, current.from);
				else onconnect(current.from, dropped);
			}
			return;
		}
		if (categoriesFor(current.from.kind, current.side).length > 0) {
			onextend(
				{ from: current.from, side: current.side, spot: contentSpot(event) },
				{ x: event.clientX, y: event.clientY }
			);
		}
	}

	function ready(kind: NodeKind, side: Side): boolean {
		return linking !== null && canLink({ kind: linking.from.kind, side: linking.side }, { kind, side });
	}

	const GRIP = 36;

	function gripOf(edge: Edge, at: Spot): LinkEnd | null {
		const ends = relinkable(edge);
		const start = portOf(edge.from.kind, spotOf(edge.from.kind, edge.from.id), 'out');
		const finish = portOf(edge.to.kind, spotOf(edge.to.kind, edge.to.id), 'in');
		if (ends.includes('to') && Math.hypot(at.x - finish.x, at.y - finish.y) <= GRIP) return 'to';
		if (ends.includes('from') && Math.hypot(at.x - start.x, at.y - start.y) <= GRIP) return 'from';
		return null;
	}

	function grabLink(event: PointerEvent, edge: Edge) {
		if (event.button !== 0 || event.altKey) return;
		const at = contentSpot(event);
		const end = gripOf(edge, at);
		if (!end) return;
		event.stopPropagation();
		(event.currentTarget as Element).setPointerCapture(event.pointerId);
		hovered = null;
		relinking = { edge, end, to: at, over: false, travel: 0 };
	}

	function dragLink(event: PointerEvent, edge: Edge) {
		const at = contentSpot(event);
		if (!relinking) {
			hoverAt = at;
			grab = gripOf(edge, at) !== null;
			return;
		}
		const over = document.elementFromPoint(event.clientX, event.clientY)?.closest('.item[data-kind]') ?? null;
		relinking = {
			...relinking,
			to: at,
			over: over !== null,
			travel: relinking.travel + Math.hypot(at.x - relinking.to.x, at.y - relinking.to.y)
		};
	}

	function dropLink(event: PointerEvent) {
		if (!relinking) return;
		const current = relinking;
		relinking = null;
		const holder = event.currentTarget as Element;
		if (holder.hasPointerCapture(event.pointerId)) holder.releasePointerCapture(event.pointerId);
		if (current.travel < THRESHOLD) return;
		const under = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>('.item[data-kind]');
		const drop = under ? { kind: under.dataset.kind as NodeKind, id: under.dataset.id ?? '' } : null;
		onrelink(current.edge, current.end, drop);
	}

	const preview = $derived.by(() => {
		if (relinking) {
			const { edge, end, to } = relinking;
			if (end === 'to') return pathBetween(portOf(edge.from.kind, spotOf(edge.from.kind, edge.from.id), 'out'), to);
			return pathBetween(to, portOf(edge.to.kind, spotOf(edge.to.kind, edge.to.id), 'in'));
		}
		if (!linking) return null;
		const from = linking.from;
		const anchor = portOf(from.kind, spotOf(from.kind, from.id), linking.side);
		return linking.side === 'out' ? pathBetween(anchor, linking.to) : pathBetween(linking.to, anchor);
	});

	function pointerdown(event: PointerEvent, kind: NodeKind, id: string) {
		if (event.button !== 0) return;
		origin = {
			x: event.clientX,
			y: event.clientY,
			spot: spotOf(kind, id),
			pointer: event.pointerId
		};
		moved = false;
		(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
	}

	function pointermove(event: PointerEvent, kind: NodeKind, id: string) {
		if (!origin || origin.pointer !== event.pointerId) return;
		const dx = event.clientX - origin.x;
		const dy = event.clientY - origin.y;
		if (!moved && Math.hypot(dx, dy) < THRESHOLD) return;
		moved = true;
		drag = {
			key: keyOf(kind, id),
			spot: clampSpot(snapToGrid({ x: origin.spot.x + dx, y: origin.spot.y + dy }))
		};
	}

	function pointerup(event: PointerEvent, kind: NodeKind, id: string) {
		if (!origin || origin.pointer !== event.pointerId) return;
		const target = event.currentTarget as HTMLElement;
		if (target.hasPointerCapture(event.pointerId)) target.releasePointerCapture(event.pointerId);
		if (moved && drag) onmove({ kind, id }, drag.spot);
		drag = null;
		origin = null;
	}

	function chosen(pick: Pick): boolean {
		return selection.some((p) => samePick(p, pick));
	}

	function click(event: MouseEvent, kind: NodeKind, id: string) {
		if (moved) {
			moved = false;
			return;
		}
		onpick({ kind, id }, event.shiftKey || event.ctrlKey || event.metaKey);
	}

	const ARROWS: Record<string, Spot> = {
		ArrowLeft: { x: -STEP, y: 0 },
		ArrowRight: { x: STEP, y: 0 },
		ArrowUp: { x: 0, y: -STEP },
		ArrowDown: { x: 0, y: STEP }
	};

	function keydown(event: KeyboardEvent, kind: NodeKind, id: string) {
		const delta = ARROWS[event.key];
		if (!delta || !event.altKey) return;
		event.preventDefault();
		const from = spotOf(kind, id);
		onmove({ kind, id }, clampSpot(snapToGrid({ x: from.x + delta.x, y: from.y + delta.y })));
	}
</script>

{#snippet mark(harness: HarnessKind | null, model: string)}
	{@const agent = agentOf(harnesses, harness, model)}
	{#if agent}
		<span class="node__badge" role="img" aria-label={agent.text} title={agent.text}>
			<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
				<path d={HARNESS_ICONS[agent.harness]} />
			</svg>
		</span>
	{/if}
{/snippet}

{#snippet renamer(kind: NodeKind, id: string)}
	{#if renaming && renaming.pick.kind === kind && renaming.pick.id === id}
		<input
			class="rename"
			aria-label="Name"
			maxlength={MAX_ENTRY_NAME * 2}
			bind:value={renaming.value}
			use:focusSelect
			onblur={commitRename}
			onkeydown={renameKey}
			onpointerdown={(event) => event.stopPropagation()}
			ondblclick={(event) => event.stopPropagation()}
		/>
	{/if}
{/snippet}

{#snippet icon(key: IconKey)}
	<svg class="node__icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
		<path d={ICONS[key]} />
	</svg>
{/snippet}

<div class="graph" bind:this={root} style="width: {size.width}px; height: {size.height}px">
	<svg class="graph__links" width={size.width} height={size.height}>
		{#each links as link (link.key)}
			<path class="link link--{link.kind}" class:link--hot={hovered === link.key} class:link--lifted={relinking?.edge.key === link.edge.key} d={link.d} />
		{/each}
		{#each links.filter((l) => l.label) as link (link.key)}
			<text class="link__label" x={link.x} y={link.y - 6} text-anchor="middle">{link.label}</text>
		{/each}
		{#if preview}
			<path class="link link--draft" class:link--delete={relinking !== null && !relinking.over && removesLink(relinking.edge)} d={preview} />
		{/if}
		{#each hits as link (link.key)}
			<g
				class="hit"
				data-link={link.key}
				class:hit--cut={link.cut !== null}
				role="presentation"
				data-node
				onpointerenter={(event) => enter(event, link.key)}
				class:hit--grab={grab && hovered === link.key && relinking === null}
				onpointerdown={(event) => grabLink(event, link.edge)}
				onpointermove={(event) => dragLink(event, link.edge)}
				onpointerup={dropLink}
				onpointercancel={dropLink}
				onpointerleave={() => (hovered = null)}
								onclick={(event) => unlink(event, link.cut)}
				oncontextmenu={(event) => menu(event, link.cut)}
			>
				<path class="hit__path" d={link.d} />
				{#if hovered === link.key}
					<g class="handle" transform="translate({hoverAt.x} {hoverAt.y})">
						<circle r={link.cut ? 9 : 4} />
						{#if link.cut}
							<path d="M-3.5 -3.5l7 7M3.5 -3.5l-7 7" />
						{/if}
					</g>
					{#if link.cut}
						<title>Alt+click to disconnect</title>
					{/if}
				{/if}
			</g>
		{/each}
	</svg>

	{#each entries as entry (entry.id)}
		{@const spot = spotOf('entry', entry.id)}
		<div class="item" data-kind="entry" data-id={entry.id} style="left: {spot.x}px; top: {spot.y}px; width: {SIZE.entry.w}px; height: {SIZE.entry.h}px; --port-y: {SIZE.entry.h / 2}px">
			<button
				type="button"
				class="node node--io"
				class:node--idle={!flow.entries[entry.id].active}
				class:node--on={chosen({ kind: 'entry', id: entry.id })}
				class:node--drag={drag?.key === keyOf('entry', entry.id)}
				aria-pressed={chosen({ kind: 'entry', id: entry.id })}
				aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown Alt+ArrowLeft Alt+ArrowRight"
				onpointerdown={(event) => pointerdown(event, 'entry', entry.id)}
				onpointermove={(event) => pointermove(event, 'entry', entry.id)}
				onpointerup={(event) => pointerup(event, 'entry', entry.id)}
				onpointercancel={(event) => pointerup(event, 'entry', entry.id)}
				onclick={(event) => click(event, 'entry', entry.id)}
				onkeydown={(event) => keydown(event, 'entry', entry.id)}
				ondblclick={(event) => beginRename(event, 'entry', entry.id, entry.name)}
			>
				{@render icon(entry.kind)}
				<span class="node__name">{entry.name}</span>
				<span class="node__kind">{kindLabel(entry.kind)}</span>
			</button>
			{@render renamer('entry', entry.id)}
			<span
				class="port port--out"
				class:port--ready={ready('entry', 'out')}
				data-node
				data-port="out"
				data-kind="entry"
				data-id={entry.id}
				role="presentation"
				onpointerdown={(event) => startLink(event, 'entry', entry.id, 'out')}
				onpointermove={moveLink}
				onpointerup={endLink}
				onpointercancel={endLink}
				onclick={(event) => event.stopPropagation()}
			></span>
		</div>
	{/each}

	{#each stations as station (station.id)}
		{@const spot = spotOf('line', station.id)}
		<div
			class="item"
			data-kind="line"
			data-id={station.id}
			data-line={station.id}
			style="left: {spot.x}px; top: {spot.y}px; width: {SIZE.line.w}px; height: {SIZE.line.h}px; --port-y: {SIZE.line.h / 2}px"
		>
			<button
				type="button"
				class="node node--line"
				style="height: {nodeHeight(station.units.length)}px"
				class:node--idle={!flow.lines[station.id].active}
				class:node--on={chosen({ kind: 'line', id: station.id })}
				class:node--drag={drag?.key === keyOf('line', station.id)}
				aria-pressed={chosen({ kind: 'line', id: station.id })}
				aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown Alt+ArrowLeft Alt+ArrowRight"
				onpointerdown={(event) => pointerdown(event, 'line', station.id)}
				onpointermove={(event) => pointermove(event, 'line', station.id)}
				onpointerup={(event) => pointerup(event, 'line', station.id)}
				onpointercancel={(event) => pointerup(event, 'line', station.id)}
				onclick={(event) => click(event, 'line', station.id)}
				onkeydown={(event) => keydown(event, 'line', station.id)}
				ondblclick={(event) => beginRename(event, 'line', station.id, station.name, station.kind !== 'workflow')}
			>
				<span class="node__head">
					{#if station.kind !== 'agent'}
						{@render icon(station.kind)}
					{/if}
					<span class="node__name">{station.name || 'Missing workflow'}</span>
				</span>
				{#if !flow.lines[station.id].active}
					<span class="node__idle">{reasonLabel(flow.lines[station.id].reason)}</span>
				{/if}
				{#if count(station.skills)}
					<span class="node__skills">{count(station.skills)}</span>
				{/if}
				{#if station.kind === 'agent'}
					{@const working = isWorking(station)}
					{@const harness = station.harness}
					{@const named = agentOf(harnesses, harness, station.model)?.text ?? harnesses.find((h) => h.id === harness)?.label ?? 'AI agent'}
					{@const label = `${named}${working ? ', working' : ''}`}
					<span class="node__robot" class:node__robot--working={working} role="img" aria-label={label} title={label}>
						{#if harness}
							<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
								<path d={HARNESS_ICONS[harness]} />
							</svg>
						{:else}
							<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
								<path d={ICONS.Agent} />
							</svg>
						{/if}
						{#if working}
							<span class="node__bars" aria-hidden="true"><i></i><i></i><i></i></span>
						{/if}
					</span>
				{:else}
					{@render mark(station.harness, station.model)}
				{/if}
			</button>
			{@render renamer('line', station.id)}

			<span
				class="port port--in"
				class:port--ready={ready('line', 'in')}
				data-node
				data-port="in"
				data-kind="line"
				data-id={station.id}
				role="presentation"
				onpointerdown={(event) => startLink(event, 'line', station.id, 'in')}
				onpointermove={moveLink}
				onpointerup={endLink}
				onpointercancel={endLink}
				onclick={(event) => event.stopPropagation()}
			></span>
			{#if station.kind !== 'router'}
				<span
					class="port port--out"
					class:port--ready={ready('line', 'out')}
					data-node
					data-port="out"
					data-kind="line"
					data-id={station.id}
					role="presentation"
					onpointerdown={(event) => startLink(event, 'line', station.id, 'out')}
					onpointermove={moveLink}
					onpointerup={endLink}
					onpointercancel={endLink}
					onclick={(event) => event.stopPropagation()}
				></span>
			{/if}
		</div>
	{/each}

	{#each boxes as { unit, at } (unit.id)}
		<button
			type="button"
			use:tracked={unit.id}
			class="box box--{unit.state}"
			class:box--on={unit.id === selected}
			style="left: {at.x}px; top: {at.y}px; width: {BOX.w}px; height: {BOX.h}px"
			title={unit.title}
			aria-pressed={unit.id === selected}
			onclick={() => onselect(unit.id)}
		>
			<span class="box__title">{unit.title}</span>
			<span class="box__state">{stateLabel(unit.state)}</span>
		</button>
	{/each}

	{#each exits as exit (exit.id)}
		{@const spot = spotOf('exit', exit.id)}
		<div class="item" data-kind="exit" data-id={exit.id} style="left: {spot.x}px; top: {spot.y}px; width: {SIZE.exit.w}px; height: {SIZE.exit.h}px; --port-y: {SIZE.exit.h / 2}px">
			<button
				type="button"
				class="node node--io"
				class:node--idle={!flow.exits[exit.id].active}
				class:node--on={chosen({ kind: 'exit', id: exit.id })}
				class:node--drag={drag?.key === keyOf('exit', exit.id)}
				aria-pressed={chosen({ kind: 'exit', id: exit.id })}
				aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown Alt+ArrowLeft Alt+ArrowRight"
				onpointerdown={(event) => pointerdown(event, 'exit', exit.id)}
				onpointermove={(event) => pointermove(event, 'exit', exit.id)}
				onpointerup={(event) => pointerup(event, 'exit', exit.id)}
				onpointercancel={(event) => pointerup(event, 'exit', exit.id)}
				onclick={(event) => click(event, 'exit', exit.id)}
				onkeydown={(event) => keydown(event, 'exit', exit.id)}
				ondblclick={(event) => beginRename(event, 'exit', exit.id, exit.name)}
			>
				{@render icon(exit.kind)}
				<span class="node__name">{exit.name}</span>
				{@render mark(exit.harness, exit.model)}
			</button>
			{@render renamer('exit', exit.id)}
			<span
				class="port port--in"
				class:port--ready={ready('exit', 'in')}
				data-node
				data-port="in"
				data-kind="exit"
				data-id={exit.id}
				role="presentation"
				onpointerdown={(event) => startLink(event, 'exit', exit.id, 'in')}
				onpointermove={moveLink}
				onpointerup={endLink}
				onpointercancel={endLink}
				onclick={(event) => event.stopPropagation()}
			></span>
		</div>
	{/each}
</div>

<style lang="scss">
	.graph {
		position: relative;

		&__links {
			position: absolute;
			inset: 0;
			pointer-events: none;
			overflow: visible;
		}
	}

	.link {
		fill: none;
		stroke-linecap: round;

		&--chain {
			stroke: $neutral-300;
			stroke-width: 2;
		}

		&--io {
			stroke: $neutral-400;
			stroke-width: 1.5;
			stroke-dasharray: 2 4;
		}

		&--route {
			stroke: $primary-400;
			stroke-width: 2;
		}

		&__label {
			font-size: $text-xs;
			font-weight: $font-medium;
			fill: $primary-700;
			stroke: $neutral-50;
			stroke-width: 4px;
			paint-order: stroke;
			stroke-linejoin: round;
		}
	}

	.item {
		position: absolute;
	}

	.rename {
		@include input-base;
		position: absolute;
		top: $space-1;
		left: $space-2;
		right: $space-2;
		z-index: 3;
		width: auto;
		padding-top: 2px;
		padding-bottom: 2px;
		font-weight: $font-medium;
	}

	.node__robot {
		position: absolute;
		left: 50%;
		bottom: -0.625rem;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: 0.25rem;
		width: 1.5rem;
		height: 1.5rem;
		color: $neutral-700;
		background: $neutral-0;
		border: 1px solid $neutral-200;
		border-radius: 9999px;
		transform: translateX(-50%);
		transition: width $transition-fast, border-color $transition-fast;

		svg {
			flex: 0 0 auto;
			width: 0.875rem;
			height: 0.875rem;
		}

		&--working {
			width: 3.25rem;
			color: $primary-700;
			border-color: $primary-300;
		}
	}

	.node__bars {
		display: inline-flex;
		align-items: center;
		gap: 2px;
		height: 0.75rem;

		i {
			width: 3px;
			height: 100%;
			background: currentColor;
			border-radius: 9999px;
			transform-origin: center;
			animation: think 1s ease-in-out infinite;

			&:nth-child(2) { animation-delay: 0.15s; }
			&:nth-child(3) { animation-delay: 0.3s; }
		}
	}

	@keyframes think {
		0%, 100% { transform: scaleY(0.35); }
		50% { transform: scaleY(1); }
	}

	@media (prefers-reduced-motion: reduce) {
		.node__bars i {
			animation: none;
			transform: scaleY(0.7);
		}
	}

	.node--idle .node__robot {
		color: $neutral-500;
	}

	.node__badge {
		position: absolute;
		right: 0.625rem;
		bottom: -0.5rem;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 1.25rem;
		height: 1.25rem;
		color: $neutral-700;
		background: $neutral-0;
		border: 1px solid $neutral-200;
		border-radius: 9999px;

		svg {
			width: 0.75rem;
			height: 0.75rem;
		}
	}

	.hit {
		&__path {
			fill: none;
			stroke: transparent;
			stroke-width: 14;
			pointer-events: stroke;
		}
	}

	.link--hot {
		stroke: $primary-500;
		stroke-width: 3;
	}

	.handle {
		pointer-events: none;

		circle {
			fill: $neutral-0;
			stroke: $primary-500;
			stroke-width: 1.5;
		}

		path {
			fill: none;
			stroke: $error-700;
			stroke-width: 1.75;
			stroke-linecap: round;
		}
	}

	.link--lifted { opacity: 0.2; }

	.hit--grab .hit__path { cursor: grab; }

	.link--draft.link--delete { stroke: $error-700; }

	.link--draft {
		stroke: $primary-500;
		stroke-width: 2;
		stroke-dasharray: 4 4;
	}

	.port {
		position: absolute;
		width: 0.75rem;
		height: 0.75rem;
		background: $neutral-0;
		border: 2px solid $neutral-400;
		border-radius: $radius-full;
		cursor: crosshair;
		touch-action: none;
		transition: border-color $transition-fast, transform $transition-fast;

		&--in {
			left: -0.375rem;
			top: calc(var(--port-y) - 0.375rem);
		}

		&--out {
			right: -0.375rem;
			top: calc(var(--port-y) - 0.375rem);
		}

		&:hover,
		&--ready {
			border-color: $primary-500;
			transform: scale(1.3);
		}

		&--ready { background: $primary-50; }
	}

	.node {
		@include card;
		position: relative;
		display: flex;
		flex-direction: column;
		justify-content: flex-start;
		gap: $space-2;
		width: 100%;
		height: 100%;
		padding: $space-2 $space-3;
		font-size: $text-sm;
		font-weight: $font-semibold;
		color: $neutral-900;
		text-align: left;
		cursor: grab;
		touch-action: none;
		user-select: none;
		transition: border-color $transition-fast, box-shadow $transition-fast;

		&:hover { border-color: $neutral-300; }

		&:focus-visible {
			outline: 2px solid $primary-500;
			outline-offset: 2px;
		}

		&--on,
		&--on:hover {
			border-color: $primary-500;
			box-shadow: 0 0 0 3px color-mix(in srgb, #{$primary-500} 25%, transparent);
		}

		&--idle {
			background: $neutral-50;
			border-style: dashed;
			color: $neutral-500;

			.node__icon { opacity: 0.6; }
		}

		&__idle {
			font-family: $font-mono;
			font-size: $text-xs;
			font-weight: $font-normal;
			color: $neutral-500;
		}

		&--io {
			flex-direction: row;
			align-items: flex-start;
			padding: $space-2 $space-3;
			font-weight: $font-normal;
		}

		&__head {
			display: flex;
			align-items: center;
			gap: $space-2;
			min-width: 0;

			.node__icon { margin-top: 0; }
		}

		&__icon {
			flex: 0 0 auto;
			width: 1rem;
			height: 1rem;
			margin-top: 2px;
			color: $neutral-500;
		}

		&__name {
			flex: 1 1 auto;
			min-width: 0;
			@include truncate;
		}

		&__kind {
			flex: 0 0 auto;
			font-family: $font-mono;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__skills {
			font-size: $text-xs;
			font-weight: $font-normal;
			color: $neutral-500;
			white-space: nowrap;
		}
	}

	.node--drag {
		cursor: grabbing;
		box-shadow: 0 6px 18px color-mix(in srgb, #{$neutral-900} 18%, transparent);
	}

	.box {
		--tone: #{$neutral-600};
		position: absolute;
		display: flex;
		flex-direction: column;
		justify-content: center;
		padding: 0 $space-2;
		line-height: 1.25;
		text-align: left;
		background: $neutral-0;
		border: 1px solid var(--tone);
		border-bottom-width: 3px;
		border-radius: $radius-md;
		box-shadow: $shadow-sm;
		cursor: pointer;
		transition: box-shadow $transition-fast;

		&--in_progress { --tone: #{$primary-600}; }
		&--waiting { --tone: #{$warning-700}; }
		&--stalled { --tone: #{$neutral-600}; }
		&--rejected { --tone: #{$error-700}; }
		&--done { --tone: #{$success-700}; }

		&:hover { box-shadow: $shadow-md; }

		&--on,
		&--on:hover { box-shadow: 0 0 0 3px color-mix(in srgb, var(--tone) 30%, transparent); }

		&:focus-visible {
			outline: 2px solid $primary-500;
			outline-offset: 2px;
		}

		&__title {
			font-size: $text-xs;
			font-weight: $font-medium;
			color: $neutral-900;
			@include truncate;
		}

		&__state {
			font-size: $text-xs;
			color: var(--tone);
			@include truncate;
		}
	}
</style>
