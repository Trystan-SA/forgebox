<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import type { Automation } from '#lib/api/types';
	import { createFactory, listAutomations } from '#lib/api/client';
	import { projectStore } from '#lib/stores/projects.svelte';
	import { failureMessage } from '#lib/work/errors';

	let automations = $state<Automation[]>([]);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let name = $state('');
	let lines = $state<string[]>([]);
	let busy = $state(false);

	onMount(async () => {
		try {
			automations = await listAutomations();
		} catch (err) {
			error = failureMessage('Workflows not loaded', err);
		} finally {
			loading = false;
		}
	});

	function toggle(id: string) {
		lines = lines.includes(id) ? lines.filter((l) => l !== id) : [...lines, id];
	}

	async function create(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			const factory = await createFactory({
				project_id: projectStore.selectedId ?? '',
				name: name.trim(),
				lines
			});
			await goto(`/factory?factory=${factory.id}`);
		} catch (err) {
			error = failureMessage('Factory not created', err);
		} finally {
			busy = false;
		}
	}
</script>

<form class="new" onsubmit={create}>
	<h1>New factory</h1>

	<div class="new__field">
		<label for="factory-name">Name</label>
		<input id="factory-name" bind:value={name} />
	</div>

	<fieldset class="new__lines">
		<legend>Workflows, in order</legend>
		{#if loading}
			<p class="new__note">Loading</p>
		{:else if automations.length === 0}
			<p class="new__note">No workflow yet. <a href="/automations/new">New workflow</a></p>
		{:else}
			{#each automations as automation (automation.id)}
				{@const position = lines.indexOf(automation.id) + 1}
				<label class="new__line">
					<input type="checkbox" checked={position > 0} onchange={() => toggle(automation.id)} />
					<span class="new__line-name">{automation.name}</span>
					{#if position > 0}
						<span class="new__position">{position}</span>
					{/if}
				</label>
			{/each}
		{/if}
	</fieldset>

	{#if error}
		<p class="new__error">{error}</p>
	{/if}

	<button type="submit" class="btn-primary" disabled={busy || !name.trim() || lines.length === 0}>
		Create factory
	</button>
</form>

<style lang="scss">
	.new {
		@include card;
		display: flex;
		flex-direction: column;
		gap: $space-4;
		max-width: 28rem;
		padding: $space-8;

		h1 {
			font-size: $text-2xl;
			font-weight: $font-bold;
			color: $neutral-900;
		}

		&__field {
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

		&__lines {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			margin: 0;
			padding: 0;
			border: 0;

			legend {
				margin-bottom: $space-2;
				padding: 0;
				font-size: $text-sm;
				font-weight: $font-medium;
				color: $neutral-700;
			}
		}

		&__line {
			display: flex;
			align-items: center;
			gap: $space-2;
			font-size: $text-sm;
			color: $neutral-800;
		}

		&__line-name { flex: 1; }

		&__position {
			@include badge;
			background: $primary-50;
			color: $primary-700;
		}

		&__note {
			font-size: $text-sm;
			color: $neutral-500;

			a { color: $primary-600; }
		}

		&__error {
			padding: $space-3;
			font-size: $text-sm;
			color: $error-700;
			background: $error-50;
			border: 1px solid $error-100;
			border-radius: $radius-lg;
		}

		.btn-primary { margin-top: $space-2; }
	}
</style>
