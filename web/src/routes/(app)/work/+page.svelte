<script lang="ts">
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import type { Handoff, Unit, UnitState } from '#lib/api/types';
	import { cancelRun, getUnit, rejectUnit, relaunchUnit, replayRun, searchRequests, sendUnit, takeUnit } from '#lib/api/client';
	import UnitHistory from '#lib/components/work/UnitHistory.svelte';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { poll } from '#lib/work/live';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import Spinner from '#lib/components/Spinner.svelte';
	import { factoryStore } from '#lib/stores/factories.svelte';
	import { projectStore } from '#lib/stores/projects.svelte';
	import { failureMessage } from '#lib/work/errors';
	import { defaultTarget, sendTargets, unitHref, whereLabel, workQuery } from '#lib/work/history';
	import { formatAt } from '#lib/work/journal';
	import { latest } from '#lib/work/latest';
	import { PAGE_SIZE, appendPage } from '#lib/work/replay';
	import { STATE_LABELS, stateLabel } from '#lib/work/units';

	const projectId = projectStore.selectedId ?? '';
	const states = Object.entries(STATE_LABELS);
	const begin = latest();

	let typed = $state('');
	let text = $state('');
	let chosen = $state<UnitState>('');
	let units = $state<Unit[]>([]);
	let more = $state(false);
	let loading = $state(true);
	let failure = $state('');

	const filtered = $derived(text.trim() !== '' || chosen !== '');

	async function load(offset: number) {
		const current = begin();
		loading = true;
		failure = '';
		try {
			const page = await searchRequests(workQuery({ text, state: chosen }, projectId, offset));
			if (!current()) return;
			units = offset === 0 ? page : appendPage(units, page);
			more = page.length === PAGE_SIZE;
		} catch (err) {
			if (!current()) return;
			failure = failureMessage('Work not loaded', err);
		} finally {
			if (current()) loading = false;
		}
	}

	$effect(() => {
		const next = typed;
		const timer = setTimeout(() => (text = next), 250);
		return () => clearTimeout(timer);
	});

	$effect(() => {
		text;
		chosen;
		untrack(() => load(0));
	});

	const openedId = $derived(page.url.searchParams.get('unit'));
	let opened = $state<Unit | null>(null);
	let openFailure = $state('');
	let busy = $state(false);
	let handoffs = $state<Handoff[]>([]);
	let picked = $state('');

	const targets = $derived(sendTargets(factoryStore.factories));
	const target = $derived(
		targets.find((t) => t.key === picked) ??
			targets.find((t) => t.key === defaultTarget(targets, handoffs))
	);

	function keep(unit: Unit) {
		if (unit.id === openedId) opened = unit;
		units = units.map((u) => (u.id === unit.id ? unit : u));
	}

	async function read(id: string) {
		const unit = await getUnit(id);
		if (id === openedId) handoffs = unit.history;
		keep(unit);
	}

	async function send(unit: Unit) {
		if (!target) return;
		const { factoryId, lineId } = target;
		const sent = await act('Not sent', () => sendUnit(unit.id, { factory_id: factoryId, line_id: lineId }));
		if (sent) pushToast('Sent to factory', 'success', 3000);
	}

	async function open(id: string) {
		openFailure = '';
		try {
			await read(id);
		} catch (err) {
			if (id === openedId) openFailure = failureMessage('History not loaded', err);
		}
	}

	$effect(() => {
		const id = openedId;
		if (!id) return;
		untrack(() => {
			opened = units.find((u) => u.id === id) ?? null;
			handoffs = [];
			picked = '';
			void open(id);
		});
		return poll({
			every: 3000,
			load: () => read(id),
			onFailure: (err) => pushToast(failureMessage('History not refreshed', err), 'error', 5000)
		});
	});

	async function act(failed: string, action: () => Promise<Unit>): Promise<boolean> {
		busy = true;
		try {
			keep(await action());
			return true;
		} catch (err) {
			pushToast(failureMessage(failed, err), 'error', 5000);
			return false;
		} finally {
			busy = false;
		}
	}

	async function take(unit: Unit) {
		if (await act('Not taken', () => takeUnit(unit.id))) await goto(`/workbench?unit=${unit.id}`);
	}
</script>

{#if openedId}
	<div class="work work--unit">
		{#if openFailure}
			<a class="work__back" href="/work">← All work</a>
			<LoadError message={openFailure} onaction={() => open(openedId)} />
		{:else if opened?.id !== openedId}
			<div class="work__loading" role="status"><Spinner /><span>Loading</span></div>
		{:else}
			{#key opened.id}
				<UnitHistory
					unit={opened}
					factories={factoryStore.factories}
					{targets}
					{target}
					{busy}
					onpick={(key) => (picked = key)}
					onsend={send}
					onreplay={(unit, runId) => act('Not replayed', () => replayRun(unit.id, runId))}
					onrelaunch={(unit) => act('Not relaunched', () => relaunchUnit(unit.id))}
					oncancel={(unit) => act('Not cancelled', () => cancelRun(unit.id))}
					ontake={take}
					onreject={(unit, reason) => act('Not rejected', () => rejectUnit(unit.id, reason))}
				/>
			{/key}
		{/if}
	</div>
{:else}
<div class="work">
	<h1 class="work__title">All work</h1>

	<div class="work__filters">
		<input class="work__search" type="search" aria-label="Search work" placeholder="Search" autocomplete="off" bind:value={typed} />
		<select class="work__state" aria-label="State" bind:value={chosen}>
			<option value="">Any state</option>
			{#each states as [value, label] (value)}
				<option {value}>{label}</option>
			{/each}
		</select>
	</div>

	{#if failure}
		<LoadError message={failure} busy={loading} onaction={() => load(0)} />
	{:else if units.length === 0 && loading}
		<div class="work__loading" role="status"><Spinner /><span>Loading</span></div>
	{:else if units.length === 0 && filtered}
		<p class="work__none">No work matches.</p>
	{:else if units.length === 0}
		<EmptyState title="No work yet" description="Each request run in a factory and each worker shows here.">
			{#snippet action()}
				<a href="/factory" class="btn-primary">Open factory</a>
			{/snippet}
		</EmptyState>
	{:else}
		<ul class="work__list">
			{#each units as unit (unit.id)}
				<li>
					<a class="work__row" href={unitHref(unit)}>
						<span class="work__name" title={unit.title}>{unit.title || unit.request}</span>
						<span class="work__where">{whereLabel(unit, factoryStore.factories)}</span>
						<span class="work__status work__status--{unit.state || 'none'}">{stateLabel(unit.state)}</span>
						<time class="work__at" datetime={unit.created_at}>{formatAt(unit.created_at)}</time>
					</a>
				</li>
			{/each}
		</ul>
		{#if more}
			<button type="button" title="Show older work" class="btn-secondary work__more" disabled={loading} onclick={() => load(units.length)}>
				Load more
			</button>
		{/if}
	{/if}
</div>
{/if}

<style lang="scss">
	.work {
		display: flex;
		flex-direction: column;
		gap: $space-4;
		max-width: 70rem;
		margin: 0 auto;

		&__back {
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $primary-700;

			&:focus-visible { outline: 2px solid $primary-500; outline-offset: 2px; }
		}

		&__title {
			font-size: $text-2xl;
			font-weight: $font-bold;
			color: $neutral-900;
		}

		&__filters {
			display: flex;
			flex-wrap: wrap;
			gap: $space-2;
		}

		&__search {
			@include input-base;
			flex: 1 1 14rem;
			width: auto;
		}

		&__state {
			@include input-base;
			flex: 0 1 14rem;
			width: auto;
		}

		&__loading {
			display: flex;
			align-items: center;
			justify-content: center;
			gap: $space-2;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__none {
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__list {
			@include card;
			margin: 0;
			padding: 0;
			overflow: hidden;
			list-style: none;

			li + li { border-top: 1px solid $neutral-100; }
		}

		&__row {
			display: flex;
			flex-wrap: wrap;
			gap: $space-1 $space-3;
			align-items: center;
			padding: $space-3 $space-4;
			color: inherit;
			text-decoration: none;

			@include md {
				display: grid;
				grid-template-columns: minmax(0, 1fr) 10rem 10rem 9rem;
			}

			&:hover { background: $neutral-50; }
			&:focus-visible { outline: 2px solid $primary-500; outline-offset: -2px; }
		}

		&__name {
			width: 100%;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-900;
			@include truncate;

			@include md { width: auto; }
		}

		&__where {
			font-size: $text-sm;
			color: $neutral-700;
			@include truncate;
		}

		&__status,
		&__at {
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__status--stalled,
		&__status--waiting { color: $warning-700; }
		&__status--rejected { color: $error-700; }
		&__status--done { color: $success-700; }

		&__at { white-space: nowrap; }

		&__more { align-self: flex-start; }
	}
</style>
