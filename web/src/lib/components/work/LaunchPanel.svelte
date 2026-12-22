<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { fade, slide } from 'svelte/transition';
	import { latest } from '#lib/work/latest';
	import { PANE_MS, PANEL_MS, motionMs, prefersReducedMotion } from '#lib/work/motion';
	import type { Factory, FactoryEntry, Unit } from '#lib/api/types';
	import { listJournal, searchRequests } from '#lib/api/client';
	import { failureMessage } from '#lib/work/errors';
	import { formatAt } from '#lib/work/journal';
	import {
		DEFAULT_SEARCH,
		PAGE_SIZE,
		appendPage,
		isFiltered,
		RANGES,
		receivedText,
		replayOf,
		requestQuery,
		summaryOf,
		type Body,
		type PastSearch
	} from '#lib/work/replay';
	import type { FieldValue } from '#lib/work/form';
	import { STATE_LABELS, stateLabel } from '#lib/work/units';
	import LoadError from '#lib/components/LoadError.svelte';
	import RequestForm from '#lib/components/work/RequestForm.svelte';

	interface Props {
		projectId: string;
		factory: Factory;
		factories: Factory[];
		entries: FactoryEntry[];
		dirty: boolean;
		onrun: (entryId: string, body: Body) => Promise<boolean>;
		onclose: () => void;
	}

	let { projectId, factory, factories, entries, dirty, onrun, onclose }: Props = $props();

	let panel = $state<HTMLElement | null>(null);
	let chosen = $state('');
	let typed = $state('');
	let search = $state<PastSearch>({ ...DEFAULT_SEARCH });
	let results = $state<Unit[]>([]);
	let more = $state(false);
	let loading = $state(false);
	let failure = $state('');
	let busy = $state<string | null>(null);
	let note = $state('');
	let preset = $state<{ values: Record<string, FieldValue>; text: string } | null>(null);
	let replaying = $state(false);
	let selected = $state<Unit | null>(null);
	const begin = latest();

	const entry = $derived(entries.find((e) => e.id === chosen) ?? entries[0] ?? null);
	const filtered = $derived(isFiltered(search));
	const states = Object.entries(STATE_LABELS);

	function factoryName(id: string): string {
		return factories.find((f) => f.id === id)?.name ?? '';
	}

	async function fetchPage(offset: number) {
		const current = begin();
		loading = true;
		failure = '';
		try {
			const page = await searchRequests(requestQuery(search, projectId, factory.id, offset, new Date()));
			if (!current()) return;
			results = offset === 0 ? page : appendPage(results, page);
			more = page.length === PAGE_SIZE;
		} catch (err) {
			if (!current()) return;
			failure = failureMessage('Past requests not loaded', err);
		} finally {
			if (current()) loading = false;
		}
	}

	$effect(() => {
		const text = typed;
		const timer = setTimeout(() => (search.text = text), 250);
		return () => clearTimeout(timer);
	});

	$effect(() => {
		if (!replaying) return;
		search.text;
		search.scope;
		search.state;
		search.range;
		projectId;
		factory.id;
		untrack(() => fetchPage(0));
	});

	function clear() {
		typed = '';
		search = { ...DEFAULT_SEARCH };
	}

	async function run(entryId: string, body: Body): Promise<boolean> {
		note = '';
		const sent = await onrun(entryId, body);
		if (sent) {
			selected = null;
			if (replaying) void fetchPage(0);
		}
		return sent;
	}

	function fresh() {
		selected = null;
		note = '';
		preset = { values: {}, text: '' };
	}

	function toggle() {
		replaying = !replaying;
		if (!replaying) fresh();
	}

	async function select(unit: Unit) {
		if (!entry || busy) return;
		busy = unit.id;
		note = '';
		try {
			const text = entry.form ? receivedText(await listJournal(unit.id)) : null;
			const replay = replayOf(entry, unit, text);
			if (!replay) {
				note = 'This request cannot be replayed through this input.';
				return;
			}
			selected = unit;
			preset = { values: replay.values, text: replay.text ?? '' };
			const left = replay.left.length > 0 ? `Left out: ${replay.left.join(', ')}. ` : '';
			const ignored = replay.ignored.length > 0 ? `Not in this form: ${replay.ignored.join(', ')}.` : '';
			note = `${left}${ignored}`.trim();
		} catch (err) {
			note = failureMessage('Request not loaded', err);
		} finally {
			busy = null;
		}
	}

	function keydown(event: KeyboardEvent) {
		if (event.key !== 'Escape' || event.target instanceof HTMLSelectElement) return;
		if (panel?.contains(document.activeElement)) onclose();
	}

	onMount(() => {
		panel?.querySelector<HTMLElement>('.request input, .request textarea, .request select')?.focus();
	});
</script>

<svelte:window onkeydown={keydown} />

<section class="panel" aria-label="Launch" bind:this={panel} transition:slide|global={{ duration: motionMs(PANEL_MS, prefersReducedMotion()) }}>
	<header class="panel__bar">
		<h2 class="panel__title">Launch</h2>
		<div class="panel__actions">
			{#if entry}
				<button type="button" class="panel__toggle" aria-expanded={replaying} onclick={toggle}>Replay a past request</button>
			{/if}
			<button type="button" class="panel__close" aria-label="Close" onclick={onclose}>
				<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
			</button>
		</div>
	</header>

	{#if !entry}
		<p class="panel__note">Add a manual input to the factory, and save it, to launch it.</p>
	{:else}
		<div class="panel__body">
			<div class="panel__new">
				{#if entries.length > 1}
					<label class="panel__entry">
						Input
						<select bind:value={chosen} onchange={fresh}>
							{#each entries as e (e.id)}
								<option value={e.id}>{e.name}</option>
							{/each}
						</select>
					</label>
				{/if}
				{#if note}
					<p class="panel__note panel__note--tight" role="status">{note}</p>
				{/if}
				{#if selected}
					<p class="panel__selected">
						<span class="panel__selected-title"><span class="panel__muted">Replaying</span> {selected.title || selected.request}</span>
						<button type="button" class="panel__link" onclick={fresh}>New request</button>
					</p>
				{/if}
				<RequestForm
					form={entry.form}
					entryId={entry.id}
					action={selected ? 'Replay' : 'Run'}
					note={dirty ? 'Saves the factory first' : ''}
					{preset}
					onsend={(body) => run(entry.id, body)}
				/>
			</div>

			{#if replaying}
			<div class="panel__past" in:fade|global={{ duration: motionMs(PANE_MS, prefersReducedMotion()) }}>
				<h3 class="panel__heading">Past requests</h3>
				<div class="panel__filters">
					<input class="panel__search" type="search" aria-label="Search past requests" placeholder="Search" bind:value={typed} />
					<select aria-label="Factory" bind:value={search.scope}>
						<option value="this">This factory</option>
						<option value="all">All factories</option>
					</select>
					<select aria-label="State" bind:value={search.state}>
						<option value="">Any state</option>
						{#each states as [value, label] (value)}
							<option {value}>{label}</option>
						{/each}
					</select>
					<select aria-label="Date" bind:value={search.range}>
						{#each RANGES as range (range.id)}
							<option value={range.id}>{range.label}</option>
						{/each}
					</select>
				</div>

				<div class="panel__results">
					{#if failure}
						<LoadError message={failure} busy={loading} onaction={() => fetchPage(0)} />
					{:else if results.length === 0}
						{#if loading}
							<p class="panel__note">Loading</p>
						{:else}
							<p class="panel__note">
								{filtered ? 'No past request matches.' : 'No past request.'}
								{#if filtered}
									<button type="button" class="panel__link" onclick={clear}>Clear</button>
								{/if}
							</p>
						{/if}
					{:else}
						<ul class="panel__list">
							{#each results as unit (unit.id)}
								<li>
									<button type="button" class="past" class:past--on={selected?.id === unit.id} aria-pressed={selected?.id === unit.id} disabled={busy !== null} onclick={() => select(unit)}>
										<span class="past__text">
											<span class="past__title">{unit.title || unit.request}</span>
											<span class="past__summary">{summaryOf(unit)}</span>
										</span>
										<span class="past__factory">{factoryName(unit.factory_id)}</span>
										<span class="past__state">{stateLabel(unit.state)}</span>
										<time class="past__at" datetime={unit.created_at}>{formatAt(unit.created_at)}</time>
									</button>
								</li>
							{/each}
						</ul>
						{#if more}
							<button type="button" class="btn-secondary panel__more" disabled={loading} onclick={() => fetchPage(results.length)}>
								Load more
							</button>
						{/if}
					{/if}
				</div>
			</div>
			{/if}
		</div>
	{/if}
</section>

<style lang="scss">
	.panel {
		display: flex;
		flex-direction: column;
		flex: 0 0 auto;
		height: min(26rem, 55vh);
		background: $neutral-0;
		border-top: 1px solid $neutral-200;
		box-shadow: 0 -4px 12px rgba(17, 24, 39, 0.06);

		&__bar {
			display: flex;
			align-items: center;
			justify-content: space-between;
			min-height: 3rem;
			padding: 0 $space-3 0 $space-4;
			border-bottom: 1px solid $neutral-200;
		}

		&__title {
			margin: 0;
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
		}

		&__close {
			display: inline-flex;
			width: 2rem;
			height: 2rem;
			align-items: center;
			justify-content: center;
			color: $neutral-700;
			background: transparent;
			border: none;
			border-radius: $radius-lg;
			cursor: pointer;

			svg { width: 1rem; height: 1rem; }
			&:hover { background: $neutral-100; }
			&:focus-visible { outline: 2px solid $primary-500; }
		}

		&__body {
			display: flex;
			flex: 1 1 auto;
			flex-direction: column;
			gap: $space-4;
			min-height: 0;
			padding: $space-4;
			overflow-y: auto;

			@include lg {
				flex-direction: row;
				gap: $space-8;
				overflow: hidden;
			}
		}

		&__new {
			display: flex;
			flex: none;
			flex-direction: column;
			gap: $space-3;

			@include lg {
				flex: 0 0 22rem;
				min-height: 0;
			}
		}

		&__actions {
			display: flex;
			align-items: center;
			gap: $space-2;
		}

		&__toggle {
			padding: $space-1 $space-3;
			font-size: $text-sm;
			color: $neutral-700;
			background: transparent;
			border: 1px solid $neutral-300;
			border-radius: $radius-lg;
			cursor: pointer;

			&:hover { background: $neutral-50; }
			&:focus-visible { outline: 2px solid $primary-500; }
			&[aria-expanded='true'] { color: $primary-700; background: $primary-50; border-color: $primary-500; }
		}

		&__selected {
			display: flex;
			align-items: center;
			justify-content: space-between;
			gap: $space-3;
			margin: 0;
			padding: 0 2px;
			font-size: $text-sm;
			color: $neutral-700;
		}

		&__muted { color: $neutral-500; font-weight: $font-normal; }

		&__selected-title { min-width: 0; font-weight: $font-medium; @include truncate; }

		&__note--tight { padding: 0; }

		&__entry {
			display: flex;
			flex-direction: column;
			gap: $space-1;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-700;

			select { @include input-base; }
		}

		&__past {
			display: flex;
			flex: none;
			flex-direction: column;
			gap: $space-3;
			min-width: 0;

			@include lg {
				flex: 1 1 auto;
				min-height: 0;
			}
		}

		&__heading {
			margin: 0;
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
		}

		&__filters {
			display: grid;
			grid-template-columns: repeat(3, minmax(0, 1fr));
			gap: $space-2;

			select { @include input-base; }
		}

		&__search {
			@include input-base;
			grid-column: 1 / -1;
		}

		&__results {
			display: flex;
			flex-direction: column;
			gap: $space-3;
			min-height: 0;
			overflow-y: auto;
		}

		&__list {
			display: flex;
			flex-direction: column;
			margin: 0;
			padding: 0;
			list-style: none;
		}

		&__note {
			margin: 0;
			padding: $space-4;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__link {
			padding: 0;
			margin-left: $space-1;
			font-size: $text-sm;
			color: $primary-700;
			text-decoration: underline;
			background: none;
			border: none;
			cursor: pointer;

			&:focus-visible { outline: 2px solid $primary-500; }
		}

		&__more { align-self: flex-start; }
	}

	.past {
		display: grid;
		grid-template-columns: 1fr auto;
		align-items: center;
		width: 100%;
		gap: $space-1 $space-3;
		padding: $space-2;
		text-align: left;
		background: transparent;
		border: none;
		border-top: 1px solid $neutral-100;
		cursor: pointer;

		@include lg {
			grid-template-columns: minmax(0, 1fr) 9rem 7rem 8rem;
		}

		&:hover { background: $neutral-50; }
		&:focus-visible { outline: 2px solid $primary-500; outline-offset: -2px; }
		&:disabled { cursor: progress; }
		&--on { background: $primary-50; box-shadow: inset 3px 0 0 $primary-600; }

		&__text {
			display: flex;
			flex-direction: column;
			min-width: 0;
			grid-column: 1 / -1;

			@include lg { grid-column: auto; }
		}

		&__title {
			font-size: $text-sm;
			color: $neutral-900;
			@include truncate;
		}

		&__summary {
			font-size: $text-xs;
			color: $neutral-500;
			@include truncate;
		}

		&__factory {
			font-size: $text-sm;
			color: $neutral-700;
			@include truncate;
		}

		&__state,
		&__at {
			font-size: $text-xs;
			color: $neutral-500;
		}
	}
</style>
