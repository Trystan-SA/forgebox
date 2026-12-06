<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import type { Factory, LineSkill, Skill, Unit } from '#lib/api/types';
	import {
		listFactories,
		listSkills,
		listUnits,
		rejectUnit,
		setLineSkills,
		shareSkill,
		takeUnit
	} from '#lib/api/client';
	import LoadError from '#lib/components/LoadError.svelte';
	import { ids, lineSkillsOf, withSkill, withoutSkill } from '#lib/skills/line';
	import FactoryGraph from '#lib/components/work/FactoryGraph.svelte';
	import { projectStore } from '#lib/stores/projects.svelte';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { canReject, canTake, lineName, stateLabel, stations } from '#lib/work/units';
	import { failureMessage } from '#lib/work/errors';

	let factories = $state<Factory[]>([]);
	let units = $state<Unit[]>([]);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let selectedId = $state<string | null>(null);
	let reason = $state('');
	let busy = $state(false);
	let skills = $state<Skill[]>([]);
	let skillsError = $state<string | null>(null);
	let lines = $state<Record<string, { busy: boolean; status: { kind: 'saved' | 'error'; message: string } | null }>>({});

	const projectId = projectStore.selectedId ?? '';

	const factory = $derived(
		factories.find((f) => f.id === page.url.searchParams.get('factory')) ?? factories[0] ?? null
	);
	const graph = $derived(factory ? stations(factory, units) : []);
	const selected = $derived(
		units.find((u) => u.id === selectedId && u.factory_id === factory?.id) ?? null
	);
	const where = $derived(
		selected
			? [stateLabel(selected.state), lineName(factories, selected.factory_id, selected.line_id)]
					.filter(Boolean)
					.join(' · ')
			: ''
	);

	onMount(async () => {
		void loadSkills();
		try {
			[factories, units] = await Promise.all([
				listFactories(projectId),
				listUnits(projectId, 'factory')
			]);
		} catch (err) {
			error = failureMessage('Factory not loaded', err);
		} finally {
			loading = false;
		}
	});

	async function loadSkills() {
		skillsError = null;
		try {
			skills = await listSkills(projectId);
		} catch (err) {
			skillsError = failureMessage('Skills not loaded', err);
		}
	}

	function lineKey(factoryId: string, lineId: string): string {
		return `${factoryId}/${lineId}`;
	}

	function currentIds(lineId: string): string[] {
		const line = factory?.lines?.find((l) => l.automation_id === lineId);
		return ids(line?.skills ?? []);
	}

	async function saveLine(lineId: string, order: string[], known: Skill[]) {
		if (!factory) return;
		const factoryId = factory.id;
		const key = lineKey(factoryId, lineId);
		lines[key] = { busy: true, status: null };
		try {
			await setLineSkills(factoryId, lineId, order);
			const saved = lineSkillsOf(order, known);
			factories = factories.map((f) =>
				f.id === factoryId
					? {
							...f,
							lines: (f.lines ?? []).map((l) =>
								l.automation_id === lineId ? { ...l, skills: saved } : l
							)
						}
					: f
			);
			lines[key] = { busy: false, status: { kind: 'saved', message: 'Saved' } };
		} catch (err) {
			lines[key] = { busy: false, status: { kind: 'error', message: failureMessage('Skills not saved', err) } };
		}
	}

	async function addSkill(lineId: string, skill: Skill, share: boolean) {
		let known = skills;
		if (share) {
			const key = factory ? lineKey(factory.id, lineId) : lineId;
			lines[key] = { busy: true, status: null };
			try {
				const shared = await shareSkill(skill.id);
				known = skills.map((s) => (s.id === shared.id ? { ...s, ...shared } : s));
				skills = known;
			} catch (err) {
				lines[key] = { busy: false, status: { kind: 'error', message: failureMessage('Skill not shared', err) } };
				return;
			}
		}
		await saveLine(lineId, withSkill(currentIds(lineId), skill.id), known);
	}

	async function removeSkill(lineId: string, skill: LineSkill) {
		await saveLine(lineId, withoutSkill(currentIds(lineId), skill.id), skills);
	}

	function select(id: string) {
		selectedId = id;
		reason = '';
	}

	async function take(unit: Unit) {
		busy = true;
		try {
			await takeUnit(unit.id);
			await goto(`/workbench?unit=${unit.id}`);
		} catch (err) {
			pushToast(failureMessage('Not taken', err), 'error', 5000);
		} finally {
			busy = false;
		}
	}

	async function reject(event: SubmitEvent, unit: Unit) {
		event.preventDefault();
		busy = true;
		try {
			const rejected = await rejectUnit(unit.id, reason.trim());
			units = units.map((u) => (u.id === rejected.id ? rejected : u));
			reason = '';
		} catch (err) {
			pushToast(failureMessage('Not rejected', err), 'error', 5000);
		} finally {
			busy = false;
		}
	}
</script>

<div class="factory">
	{#if loading}
		<p class="factory__note">Loading</p>
	{:else if error}
		<p class="factory__error">{error}</p>
	{:else if !factory}
		<div class="factory__empty">
			<p class="factory__note">No factory yet.</p>
			<a href="/factory/new" class="btn-primary">New factory</a>
		</div>
	{:else}
		<div class="factory__header">
			<div class="factory__names">
				{#each factories as f (f.id)}
					{#if f.id === factory.id}
						<h1 class="factory__name factory__name--on">{f.name}</h1>
					{:else}
						<a href="/factory?factory={f.id}" class="factory__name">{f.name}</a>
					{/if}
				{/each}
			</div>
			<a href="/factory/new" class="btn-secondary">New factory</a>
		</div>

		{#if skillsError}
			<LoadError message={skillsError} onaction={loadSkills} />
		{/if}

		<FactoryGraph
			stations={graph}
			selected={selected?.id ?? null}
			onselect={select}
			{skills}
			lines={Object.fromEntries(
				graph.map((st) => [st.id, lines[lineKey(factory.id, st.id)] ?? { busy: false, status: null }])
			)}
			onaddskill={addSkill}
			onremoveskill={removeSkill}
		/>

		{#if selected}
			<section class="factory__unit" aria-label="Selected unit of work">
				<div class="factory__unit-text">
					<h2>{selected.title}</h2>
					<p class="factory__where">{where}</p>
					{#if selected.reason}
						<p>{selected.reason}</p>
					{/if}
				</div>
				{#if canTake(selected)}
					<button type="button" class="btn-primary" disabled={busy} onclick={() => take(selected)}>
						Take to workbench
					</button>
				{:else if canReject(selected)}
					<form class="factory__reject" onsubmit={(event) => reject(event, selected)}>
						<label for="reject-reason">Reason</label>
						<input id="reject-reason" bind:value={reason} />
						<button type="submit" class="btn-secondary" disabled={busy || !reason.trim()}>Reject</button>
					</form>
				{/if}
			</section>
		{/if}
	{/if}
</div>

<style lang="scss">
	.factory {
		display: flex;
		flex-direction: column;
		gap: $space-6;

		&__header {
			@include flex-between;
			gap: $space-4;
			flex-wrap: wrap;
		}

		&__names {
			display: flex;
			align-items: baseline;
			gap: $space-6;
			flex-wrap: wrap;
		}

		&__name {
			font-size: $text-2xl;
			font-weight: $font-bold;
			color: $neutral-400;
			text-decoration: none;

			&:hover { color: $neutral-600; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&--on,
			&--on:hover {
				color: $neutral-900;
			}
		}

		&__empty {
			display: flex;
			flex-direction: column;
			align-items: flex-start;
			gap: $space-3;
		}

		&__note {
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__error {
			font-size: $text-sm;
			color: $error-600;
		}

		&__unit {
			@include card;
			display: flex;
			align-items: flex-end;
			justify-content: space-between;
			gap: $space-6;
			flex-wrap: wrap;
			padding: $space-6;
		}

		&__unit-text {
			display: flex;
			flex-direction: column;
			gap: $space-1;
			min-width: 0;
			font-size: $text-sm;
			color: $neutral-700;

			h2 {
				font-size: $text-lg;
				font-weight: $font-semibold;
				color: $neutral-900;
			}
		}

		&__where { color: $neutral-500; }

		&__reject {
			display: flex;
			align-items: flex-end;
			gap: $space-2;
			flex-wrap: wrap;

			label {
				width: 100%;
				font-size: $text-sm;
				font-weight: $font-medium;
				color: $neutral-700;
			}

			input {
				@include input-base;
				width: 16rem;
				max-width: 100%;
			}
		}
	}
</style>
