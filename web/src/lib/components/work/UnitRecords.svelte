<script lang="ts">
	import type { ComponentProps } from 'svelte';
	import type { UnitRecord } from '#lib/api/types';
	import UnitChanges from '#lib/components/work/UnitChanges.svelte';
	import UnitJournal from '#lib/components/work/UnitJournal.svelte';
	import UnitUsage from '#lib/components/work/UnitUsage.svelte';
	import { changesOf, chosenView, latestChanges, type View } from '#lib/work/changes';

	type Props = Omit<ComponentProps<typeof UnitJournal>, 'hidden' | 'onrecords'> & { going: boolean };

	let { going, ...journal }: Props = $props();

	const unitId = $derived(journal.unitId);
	let records = $state<UnitRecord[] | null>(null);
	let picked = $state<View | null>(null);

	const record = $derived(latestChanges(records ?? []));
	const count = $derived(record ? changesOf(record.text).files.length : 0);
	const view = $derived(chosenView(picked, going, count, records !== null));

	$effect.pre(() => {
		unitId;
		records = null;
		picked = null;
	});
</script>

<div class="records" class:records--split={view !== 'journal'}>
	<div class="records__switch" role="group" aria-label="View">
		<button type="button" title="Show what happened" aria-pressed={view === 'journal'} onclick={() => (picked = 'journal')}>
			Journal
		</button>
		<button type="button" title="Show the files the run changed" aria-pressed={view === 'changes'} onclick={() => (picked = 'changes')}>
			Changes{count ? ` (${count})` : ''}
		</button>
		<button type="button" title="Show the tokens of each tool call" aria-pressed={view === 'usage'} onclick={() => (picked = 'usage')}>
			Usage
		</button>
	</div>
	<UnitJournal {...journal} hidden={view !== 'journal'} onrecords={(next) => (records = next)} />
	{#if view === 'changes'}
		{#key unitId}
			<UnitChanges {record} />
		{/key}
	{:else if view === 'usage'}
		<UnitUsage records={records ?? []} />
	{/if}
</div>

<style lang="scss">
	.records {
		display: flex;
		flex: 1 0 auto;
		flex-direction: column;
		gap: $space-2;
		min-height: 0;

		@include lg {
			&--split { flex: 1 1 0; }
		}

		&__switch {
			display: flex;
			flex-wrap: wrap;
			gap: $space-1;
			border-bottom: 1px solid $neutral-200;

			button {
				padding: $space-1 $space-3;
				font-size: $text-sm;
				font-weight: $font-medium;
				color: $neutral-600;
				background: transparent;
				border: none;
				border-bottom: 2px solid transparent;
				cursor: pointer;

				&:hover { color: $neutral-900; background: $neutral-100; }
				&:focus-visible { outline: 2px solid $primary-500; outline-offset: -2px; }

				&[aria-pressed='true'] {
					font-weight: $font-semibold;
					color: $primary-700;
					border-bottom-color: $primary-600;
				}
			}
		}
	}
</style>
