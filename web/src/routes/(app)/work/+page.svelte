<script lang="ts">
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import type { Handoff, Unit } from '#lib/api/types';
	import { cancelRun, getUnit, rejectUnit, relaunchUnit,
		continueUnit, replayRun, sendUnit, takeUnit } from '#lib/api/client';
	import UnitHistory from '#lib/components/work/UnitHistory.svelte';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { keepWork, loadWork, workStore } from '#lib/stores/work.svelte';
	import { poll } from '#lib/work/live';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import Spinner from '#lib/components/Spinner.svelte';
	import { factoryStore } from '#lib/stores/factories.svelte';
	import { failureMessage } from '#lib/work/errors';
	import { defaultTarget, sendTargets, unitHref, whereLabel } from '#lib/work/history';
	import { formatAt } from '#lib/work/journal';
	import { canRelaunch, workGroups } from '#lib/work/units';

	const SHOWN = 20;

	let text = $state('');
	let whole = $state<string[]>([]);

	const groups = $derived(workGroups(workStore.units, text));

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
		keepWork(unit);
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
			opened = workStore.units.find((u) => u.id === id) ?? null;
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
					oncontinue={(unit) => act('Not continued', () => continueUnit(unit.id))}
					oncancel={(unit) => act('Not cancelled', () => cancelRun(unit.id))}
					ontake={take}
					onreject={(unit, reason) => act('Not rejected', () => rejectUnit(unit.id, reason))}
				/>
			{/key}
		{/if}
	</div>
{:else}
{#snippet row(unit: Unit)}
	<a class="work__row" href={unitHref(unit)}>
		<span class="work__name" title={unit.title}>{unit.title || unit.request}</span>
		<span class="work__where">{whereLabel(unit, factoryStore.factories)}</span>
		<time class="work__at" datetime={unit.created_at}>{formatAt(unit.created_at)}</time>
		{#if unit.reason && unit.state !== 'done'}
			<span class="work__reason">{unit.reason}</span>
		{/if}
	</a>
{/snippet}
<div class="work">
	<h1 class="work__title">All work</h1>

	<input class="work__search" type="search" aria-label="Search work" placeholder="Search" autocomplete="off" bind:value={text} />

	{#if workStore.failure}
		<LoadError message={workStore.failure} onaction={() => loadWork().catch(() => {})} />
	{/if}

	{#if !workStore.loaded}
		{#if !workStore.failure}
			<div class="work__loading" role="status"><Spinner /><span>Loading</span></div>
		{/if}
	{:else if workStore.units.length === 0}
		<EmptyState title="No work yet" description="Each request run in a factory and each worker shows here.">
			{#snippet action()}
				<a href="/factory" class="btn-primary">Open factory</a>
			{/snippet}
		</EmptyState>
	{:else if groups.length === 0}
		<p class="work__none">No work matches.</p>
	{:else}
		{#each groups as group (group.key)}
			{@const all = whole.includes(group.key)}
			<section class="work__group" aria-labelledby="group-{group.key}">
				<h2 class="work__heading work__heading--{group.key}" id="group-{group.key}">{group.label} ({group.units.length})</h2>
				<ul class="work__list">
					{#each all ? group.units : group.units.slice(0, SHOWN) as unit (unit.id)}
						<li class="work__item">
							{@render row(unit)}
							{#if canRelaunch(unit)}
								<button type="button" class="btn-secondary work__action" title="Run the node it stopped on again" aria-label="Relaunch {unit.title}" disabled={busy} onclick={() => act('Not relaunched', () => relaunchUnit(unit.id))}>Relaunch</button>
							{/if}
						</li>
					{/each}
				</ul>
				{#if !all && group.units.length > SHOWN}
					<button type="button" title="Show every unit of this group" class="btn-secondary work__more" onclick={() => (whole = [...whole, group.key])}>Show all</button>
				{/if}
			</section>
		{/each}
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

		&--unit {
			box-sizing: border-box;
			max-width: none;
			height: 100%;
			padding: $space-4;
			overflow-y: auto;
			@include scrollbar-thin;
		}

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

		&__search {
			@include input-base;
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
				grid-template-columns: minmax(0, 1fr) 10rem 9rem;
			}

			&:hover { background: $neutral-50; }
			&:focus-visible { outline: 2px solid $primary-500; outline-offset: -2px; }
		}

		&__group {
			display: flex;
			flex-direction: column;
			gap: $space-2;
		}

		&__heading {
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;

			&--waiting,
			&--stalled { color: $warning-700; }
			&--rejected { color: $error-700; }
			&--done { color: $success-700; }
		}

		&__item {
			display: flex;
			flex-wrap: wrap;
			align-items: center;

			.work__row { flex: 1 1 14rem; min-width: 0; }
		}

		&__action { margin: 0 $space-4 0 auto; }

		&__reason {
			width: 100%;
			grid-column: 1 / -1;
			font-size: $text-xs;
			color: $neutral-600;
			overflow-wrap: anywhere;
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

		&__at {
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__at { white-space: nowrap; }

		&__more { align-self: flex-start; }
	}
</style>
