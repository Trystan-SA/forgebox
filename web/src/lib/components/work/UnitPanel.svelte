<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import type { Factory, Handoff, Unit, UpdateUnitRequest } from '$lib/api/types';
	import { getUnit, sendUnit, updateUnit } from '$lib/api/client';
	import { pushToast } from '$lib/stores/toasts.svelte';
	import { lastTake, origin } from '$lib/work/units';

	interface Props {
		unit: Unit;
		factories: Factory[];
		onchange: (unit: Unit) => void;
		onsent: (unit: Unit) => void;
	}

	let { unit, factories, onchange, onsent }: Props = $props();

	let title = $state(untrack(() => unit.title));
	let request = $state(untrack(() => unit.request));
	let take = $state<Handoff | null>(null);
	let factoryId = $state(untrack(() => factories[0]?.id ?? ''));
	let lineId = $state('');
	let busy = $state(false);

	const lines = $derived(factories.find((f) => f.id === factoryId)?.lines ?? []);
	const from = $derived(origin(take, factories));

	$effect(() => {
		if (!lines.some((l) => l.automation_id === lineId)) {
			lineId = lines[0]?.automation_id ?? '';
		}
	});

	onMount(async () => {
		try {
			take = lastTake((await getUnit(unit.id)).history);
		} catch (err) {
			pushToast(message(err, 'History not loaded'), 'error', 5000);
		}
	});

	function message(err: unknown, fallback: string): string {
		return err instanceof Error ? err.message : fallback;
	}

	async function save(): Promise<boolean> {
		const patch: UpdateUnitRequest = {};
		const trimmed = title.trim();
		if (trimmed === '') {
			title = unit.title;
		} else if (trimmed !== unit.title) {
			patch.title = trimmed;
		}
		if (request !== unit.request) patch.request = request;
		if (Object.keys(patch).length === 0) return true;
		try {
			onchange(await updateUnit(unit.id, patch));
			return true;
		} catch (err) {
			pushToast(message(err, 'Not saved'), 'error', 5000);
			return false;
		}
	}

	async function send(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		try {
			if (!(await save())) return;
			onsent(await sendUnit(unit.id, { factory_id: factoryId, line_id: lineId }));
		} catch (err) {
			pushToast(message(err, 'Not sent'), 'error', 5000);
		} finally {
			busy = false;
		}
	}
</script>

<aside class="panel" aria-label="Unit of work">
	<div class="panel__field">
		<label for="unit-title">Title</label>
		<input id="unit-title" bind:value={title} onblur={save} />
	</div>

	<div class="panel__field">
		<label for="unit-request">Request</label>
		<textarea id="unit-request" rows="8" bind:value={request} onblur={save}></textarea>
	</div>

	{#if from || unit.reason}
		<p class="panel__origin">
			{#if from}<strong>{from}</strong>{/if}
			{unit.reason}
		</p>
	{/if}

	{#if factories.length === 0}
		<p class="panel__note">No factory yet. <a href="/factory/new">New factory</a></p>
	{:else}
		<form class="panel__send" onsubmit={send}>
			{#if factories.length > 1}
				<div class="panel__field">
					<label for="send-factory">Factory</label>
					<select id="send-factory" bind:value={factoryId}>
						{#each factories as factory (factory.id)}
							<option value={factory.id}>{factory.name}</option>
						{/each}
					</select>
				</div>
			{/if}
			<div class="panel__field">
				<label for="send-line">Workflow</label>
				<select id="send-line" bind:value={lineId}>
					{#each lines as line (line.automation_id)}
						<option value={line.automation_id}>{line.name}</option>
					{/each}
				</select>
			</div>
			<button type="submit" class="btn-primary" disabled={busy || !lineId}>Send to factory</button>
		</form>
	{/if}
</aside>

<style lang="scss">
	.panel {
		display: flex;
		flex-direction: column;
		gap: $space-4;
		padding: $space-6;
		background: $neutral-0;
		overflow-y: auto;
		@include scrollbar-thin;

		&__field {
			display: flex;
			flex-direction: column;
			gap: $space-1;

			label {
				font-size: $text-sm;
				font-weight: $font-medium;
				color: $neutral-700;
			}

			input,
			textarea,
			select {
				@include input-base;
			}

			textarea { resize: vertical; }
		}

		&__origin {
			padding: $space-3;
			font-size: $text-sm;
			color: $warning-700;
			background: $warning-50;
			border: 1px solid $warning-100;
			border-radius: $radius-lg;

			strong {
				display: block;
				font-weight: $font-semibold;
			}
		}

		&__note {
			font-size: $text-sm;
			color: $neutral-500;

			a { color: $primary-600; }
		}

		&__send {
			display: flex;
			flex-direction: column;
			gap: $space-4;
			padding-top: $space-4;
			border-top: 1px solid $neutral-200;
		}
	}
</style>
