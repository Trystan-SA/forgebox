<script lang="ts">
	import type { FactoryEntry, Unit } from '#lib/api/types';
	import { listJournal } from '#lib/api/client';
	import { failureMessage } from '#lib/work/errors';
	import { formatAt } from '#lib/work/journal';
	import { receivedText, replayOf, type Body } from '#lib/work/replay';
	import RequestForm from '#lib/components/work/RequestForm.svelte';

	interface Props {
		entries: FactoryEntry[];
		past: Unit[];
		dirty: boolean;
		onsend: (entryId: string, body: Body) => Promise<boolean>;
	}

	let { entries, past, dirty, onsend }: Props = $props();

	type Mode = 'new' | 'replay';

	let mode = $state<Mode | null>(null);
	let chosen = $state('');
	let busy = $state<string | null>(null);
	let note = $state('');

	const entry = $derived(entries.find((e) => e.id === chosen) ?? entries[0] ?? null);

	function show(next: Mode) {
		mode = mode === next ? null : next;
		note = '';
	}

	async function replay(unit: Unit) {
		if (!entry || busy) return;
		busy = unit.id;
		note = '';
		try {
			const text = entry.form ? receivedText(await listJournal(unit.id)) : null;
			const again = replayOf(entry, unit, text);
			if (!again) {
				note = 'This request cannot be replayed through this input.';
				return;
			}
			if (again.skipped.length > 0) note = `Not replayed: ${again.skipped.join(', ')}.`;
			await onsend(entry.id, again.body);
		} catch (err) {
			note = failureMessage('Request not replayed', err);
		} finally {
			busy = null;
		}
	}
</script>

<section class="dock" aria-label="Test">
	<div class="dock__bar">
		<span class="dock__title">Test</span>
		<div class="dock__modes" role="group" aria-label="Test with">
			<button type="button" class="dock__mode" class:dock__mode--on={mode === 'new'} aria-pressed={mode === 'new'} onclick={() => show('new')}>
				New request
			</button>
			<button type="button" class="dock__mode" class:dock__mode--on={mode === 'replay'} aria-pressed={mode === 'replay'} onclick={() => show('replay')}>
				Replay
			</button>
		</div>
		{#if entries.length > 1}
			<select class="dock__entry" aria-label="Through input" bind:value={chosen}>
				{#each entries as e (e.id)}
					<option value={e.id}>{e.name}</option>
				{/each}
			</select>
		{/if}
		{#if dirty}
			<span class="dock__hint">Runs on the saved factory</span>
		{/if}
	</div>

	{#if mode}
		<div class="dock__body">
			{#if !entry}
				<p class="dock__note">Add a manual input to the factory, and save it, to test it.</p>
			{:else if mode === 'new'}
				<RequestForm form={entry.form} entryId={entry.id} onsend={(body) => onsend(entry.id, body)} />
			{:else if past.length === 0}
				<p class="dock__note">No request yet. Send a new one first.</p>
			{:else}
				<ul class="dock__list">
					{#each past as unit (unit.id)}
						<li class="past">
							<span class="past__title">{unit.title || unit.request}</span>
							<time class="past__at" datetime={unit.created_at}>{formatAt(unit.created_at)}</time>
							<button type="button" class="btn-secondary past__replay" disabled={busy !== null} onclick={() => replay(unit)}>
								Replay
							</button>
						</li>
					{/each}
				</ul>
			{/if}
			{#if note}
				<p class="dock__note" role="status">{note}</p>
			{/if}
		</div>
	{/if}
</section>

<style lang="scss">
	.dock {
		display: flex;
		flex-direction: column;
		flex: 0 0 auto;
		background: $neutral-0;
		border-top: 1px solid $neutral-200;

		&__bar {
			display: flex;
			align-items: center;
			gap: $space-3;
			padding: $space-1 $space-3;
		}

		&__title {
			font-size: $text-xs;
			font-weight: $font-semibold;
			color: $neutral-500;
			text-transform: uppercase;
			letter-spacing: 0.04em;
		}

		&__modes {
			display: flex;
			gap: $space-1;
		}

		&__mode {
			padding: $space-1 $space-3;
			font-size: $text-sm;
			color: $neutral-700;
			background: transparent;
			border: 1px solid transparent;
			border-radius: $radius-md;
			cursor: pointer;

			&:hover { background: $neutral-100; }
			&:focus-visible { outline: 2px solid $primary-500; }

			&--on {
				color: $primary-700;
				background: $primary-50;
				border-color: $primary-500;
			}
		}

		&__entry {
			@include input-base;
			width: auto;
			max-width: 12rem;
			padding-top: $space-1;
			padding-bottom: $space-1;
		}

		&__hint {
			margin-left: auto;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__body {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			max-height: 16rem;
			padding: $space-2 $space-3 $space-3;
			overflow-y: auto;
			border-top: 1px solid $neutral-100;
		}

		&__note {
			margin: 0;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__list {
			display: flex;
			flex-direction: column;
			margin: 0;
			padding: 0;
			list-style: none;
		}
	}

	.past {
		display: flex;
		align-items: center;
		gap: $space-3;
		padding: $space-1 0;
		border-bottom: 1px solid $neutral-100;

		&__title {
			flex: 1 1 auto;
			min-width: 0;
			font-size: $text-sm;
			color: $neutral-900;
			@include truncate;
		}

		&__at {
			flex: 0 0 auto;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__replay {
			flex: 0 0 auto;
			padding-top: $space-1;
			padding-bottom: $space-1;
		}
	}
</style>
