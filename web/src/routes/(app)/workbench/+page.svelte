<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import type { Factory, Unit } from '#lib/api/types';
	import { createUnit, listFactories, listUnits } from '#lib/api/client';
	import SessionPanel from '#lib/components/work/SessionPanel.svelte';
	import UnitPanel from '#lib/components/work/UnitPanel.svelte';
	import { projectStore } from '#lib/stores/projects.svelte';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { lineName } from '#lib/work/units';
	import { failureMessage } from '#lib/work/errors';

	let units = $state<Unit[]>([]);
	let factories = $state<Factory[]>([]);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let title = $state('');
	let busy = $state(false);

	const projectId = projectStore.selectedId ?? '';

	const selected = $derived(
		units.find((u) => u.id === page.url.searchParams.get('unit')) ?? units[0] ?? null
	);

	onMount(async () => {
		try {
			[units, factories] = await Promise.all([
				listUnits(projectId, 'workbench'),
				listFactories(projectId)
			]);
		} catch (err) {
			error = failureMessage('Workbench not loaded', err);
		} finally {
			loading = false;
		}
	});

	async function open(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		try {
			const unit = await createUnit({ project_id: projectId, title: title.trim() });
			units = [unit, ...units];
			title = '';
			await goto(`/workbench?unit=${unit.id}`);
		} catch (err) {
			pushToast(failureMessage('Not opened', err), 'error', 5000);
		} finally {
			busy = false;
		}
	}

	function changed(unit: Unit) {
		units = units.map((u) => (u.id === unit.id ? unit : u));
	}

	async function sent(unit: Unit) {
		units = units.filter((u) => u.id !== unit.id);
		pushToast(`Sent to ${lineName(factories, unit.factory_id, unit.line_id)}`, 'success');
		await goto('/workbench');
	}
</script>

<div class="bench">
	<nav class="bench__units" aria-label="Units of work">
		<form class="bench__new" onsubmit={open}>
			<label for="new-unit">New unit</label>
			<div class="bench__new-row">
				<input id="new-unit" bind:value={title} placeholder="Fix empty-cart checkout" />
				<button type="submit" class="btn-primary" disabled={busy || !title.trim()}>Open</button>
			</div>
		</form>

		{#if loading}
			<p class="bench__note">Loading</p>
		{:else if error}
			<p class="bench__error">{error}</p>
		{:else}
			<ul class="bench__list">
				{#each units as unit (unit.id)}
					<li>
						<a
							href="/workbench?unit={unit.id}"
							class="bench__unit"
							class:bench__unit--on={unit.id === selected?.id}
							aria-current={unit.id === selected?.id ? 'page' : undefined}
						>
							{unit.title}
						</a>
					</li>
				{/each}
			</ul>
		{/if}
	</nav>

	{#if selected}
		{#key selected.id}
			<SessionPanel unitId={selected.id} />
		{/key}
	{:else if !loading && !error}
		<p class="bench__empty">No unit of work on your workbench.</p>
	{/if}

	{#if selected}
		{#key selected.id}
			<UnitPanel unit={selected} {factories} onchange={changed} onsent={sent} />
		{/key}
	{/if}
</div>

<style lang="scss">
	.bench {
		display: flex;
		flex-direction: column;
		height: 100%;
		overflow-y: auto;
		background: $neutral-50;

		@include lg {
			display: grid;
			grid-template-columns: 18rem minmax(0, 1fr) 22rem;
			overflow: hidden;
		}

		&__units {
			display: flex;
			flex-direction: column;
			gap: $space-4;
			padding: $space-4;
			background: $neutral-0;
			border-bottom: 1px solid $neutral-200;

			@include lg {
				border-bottom: 0;
				border-right: 1px solid $neutral-200;
				overflow-y: auto;
				@include scrollbar-thin;
			}
		}

		&__new {
			display: flex;
			flex-direction: column;
			gap: $space-1;

			label {
				font-size: $text-sm;
				font-weight: $font-medium;
				color: $neutral-700;
			}

			input { @include input-base; }
		}

		&__new-row {
			display: flex;
			gap: $space-2;
		}

		&__list {
			display: flex;
			flex-direction: column;
			gap: $space-1;
			margin: 0;
			padding: 0;
			list-style: none;
		}

		&__unit {
			display: block;
			padding: $space-2 $space-3;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-700;
			text-decoration: none;
			border-radius: $radius-lg;

			&:hover { background: $neutral-100; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&--on,
			&--on:hover {
				background: $primary-50;
				color: $primary-700;
			}
		}

		&__empty {
			@include flex-center;
			min-height: 12rem;
			padding: $space-6;
			font-size: $text-sm;
			color: $neutral-500;

			@include lg {
				border-right: 1px solid $neutral-200;
			}
		}

		&__note {
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__error {
			font-size: $text-sm;
			color: $error-600;
		}
	}
</style>
