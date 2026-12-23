<script lang="ts">
	import { onMount } from 'svelte';
	import type { UnitSkill } from '#lib/api/types';
	import { listUnitSkills, setUnitDisabledSkills } from '#lib/api/client';
	import LoadError from '#lib/components/LoadError.svelte';
	import { groupByScope, matches } from '#lib/skills/list';
	import {
		changedNames,
		disabledIds,
		loadedLabel,
		restartNotice,
		toggled
	} from '#lib/skills/worker';
	import { sessionStore, startSession, stopSession } from '#lib/stores/sessions.svelte';
	import { isActive } from '#lib/work/session';
	import { failureMessage } from '#lib/work/errors';

	interface Props {
		unitId: string;
		title: string;
	}

	let { unitId, title }: Props = $props();

	let skills = $state<UnitSkill[]>([]);
	let baseline = $state<UnitSkill[]>([]);
	let loaded = $state(false);
	let loadError = $state<string | null>(null);
	let saveError = $state<string | null>(null);
	let saving = $state(false);
	let open = $state(false);
	let query = $state('');
	let root = $state<HTMLElement | null>(null);
	let trigger = $state<HTMLButtonElement | null>(null);

	const session = $derived(sessionStore.byUnit[unitId] ?? null);
	const running = $derived(isActive(session));
	const restarting = $derived(sessionStore.busy[unitId] === true);
	const visible = $derived(skills.filter((s) => matches(s, query)));
	const groups = $derived(groupByScope(visible));
	const notice = $derived(running ? restartNotice(changedNames(baseline, skills)) : null);

	onMount(load);

	async function load() {
		loadError = null;
		try {
			skills = await listUnitSkills(unitId);
			baseline = skills;
			loaded = true;
		} catch (err) {
			loadError = failureMessage('Skills not loaded', err);
		}
	}

	async function toggle(id: string) {
		const next = toggled(skills, id);
		saving = true;
		saveError = null;
		try {
			await setUnitDisabledSkills(unitId, disabledIds(next));
			skills = next;
			if (!running) baseline = next;
		} catch (err) {
			saveError = failureMessage('Skills not saved', err);
		} finally {
			saving = false;
		}
	}

	async function restart() {
		await stopSession(unitId);
		if (isActive(sessionStore.byUnit[unitId] ?? null)) return;
		await startSession(unitId);
		baseline = skills;
	}

	function close() {
		open = false;
		trigger?.focus();
	}

	function keydown(event: KeyboardEvent) {
		if (open && event.key === 'Escape') close();
	}

	function outside(event: PointerEvent) {
		if (open && root && event.target instanceof Node && !root.contains(event.target)) open = false;
	}
</script>

<svelte:window onkeydown={keydown} onpointerdown={outside} />

<div class="ws" bind:this={root}>
	<button
		type="button"
		class="ws__trigger"
		aria-haspopup="dialog"
		aria-expanded={open}
		bind:this={trigger}
		onclick={() => (open = !open)}
	>
		{loaded ? loadedLabel(skills) : 'Skills'}
		<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
			<path d={open ? 'm18 15-6-6-6 6' : 'm6 9 6 6 6-6'} />
		</svg>
		{#if notice}
			<span class="ws__dot" aria-hidden="true"></span>
		{/if}
	</button>

	{#if open}
		<div class="ws__menu" role="dialog" aria-label="Skills of {title}">
			{#if loadError}
				<LoadError message={loadError} onaction={load} />
			{:else if !loaded}
				<p class="ws__note">Loading</p>
			{:else if skills.length === 0}
				<p class="ws__note">No skill yet.</p>
			{:else}
				<div class="ws__search">
					<label class="ws__label" for="worker-skills-search-{unitId}">Search skills</label>
					<input
						id="worker-skills-search-{unitId}"
						class="ws__input"
						type="text"
						autocomplete="off"
						placeholder="Search skills"
						bind:value={query}
					/>
				</div>
				<div class="ws__list">
					{#each [['Project', groups.project], ['Personal', groups.personal]] as [heading, list] (heading)}
						{#if (list as UnitSkill[]).length > 0}
							<div class="ws__group">{heading}</div>
							{#each list as UnitSkill[] as skill (skill.id)}
								<label class="ws__row" class:ws__row--off={!skill.enabled}>
									<input
										type="checkbox"
										checked={skill.enabled}
										disabled={saving}
										onchange={() => toggle(skill.id)}
									/>
									<span class="ws__name">{skill.name}</span>
									{#if !skill.enabled}
										<span class="ws__off">Off</span>
									{/if}
								</label>
							{/each}
						{/if}
					{/each}
					{#if visible.length === 0}
						<p class="ws__note">No skill matches.</p>
					{/if}
				</div>
			{/if}

			<div class="ws__foot">
				{#if saveError}
					<p class="ws__error" role="alert">{saveError}</p>
				{/if}
				{#if notice}
					<p class="ws__notice" role="status">{notice}</p>
				{/if}
				<div class="ws__actions">
					<a class="ws__link" href="/skills">Manage skills</a>
					{#if notice}
						<button type="button" class="btn-primary" disabled={restarting} onclick={restart}>
							{restarting ? 'Restarting' : 'Restart'}
						</button>
					{/if}
				</div>
			</div>
		</div>
	{/if}
</div>

<style lang="scss">
	.ws {
		position: relative;

		&__trigger {
			position: relative;
			display: inline-flex;
			align-items: center;
			gap: $space-2;
			padding: $space-1 $space-3;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-700;
			background: $neutral-0;
			border: 1px solid $neutral-300;
			border-radius: $radius-lg;
			cursor: pointer;
			transition: background $transition-fast;

			svg { width: 0.875rem; height: 0.875rem; }

			&:hover { background: $neutral-50; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}
		}

		&__dot {
			position: absolute;
			top: -3px;
			right: -3px;
			width: 0.5rem;
			height: 0.5rem;
			background: $solid-warning-600;
			border-radius: $radius-full;
		}

		&__menu {
			position: absolute;
			top: 100%;
			right: 0;
			z-index: 20;
			display: flex;
			flex-direction: column;
			width: min(20rem, calc(100vw - #{$space-8}));
			margin-top: $space-2;
			padding: $space-2;
			background: $neutral-0;
			border: 1px solid $neutral-200;
			border-radius: $radius-xl;
			box-shadow: $shadow-lg;
		}

		&__search { padding: $space-1 $space-1 $space-2; }

		&__label {
			position: absolute;
			left: -9999px;
		}

		&__input { @include input-base; }

		&__list {
			max-height: 16rem;
			overflow-y: auto;
			@include scrollbar-thin;
		}

		&__group {
			padding: $space-2 $space-2 $space-1;
			font-size: $text-xs;
			font-weight: $font-medium;
			color: $neutral-500;
		}

		&__row {
			display: flex;
			align-items: center;
			gap: $space-3;
			padding: $space-2;
			border-radius: $radius-lg;
			cursor: pointer;

			&:hover { background: $neutral-50; }

			&:focus-within {
				outline: 2px solid $primary-500;
				outline-offset: -2px;
			}

			&--off { background: $neutral-50; }
		}

		&__name {
			font-family: $font-mono;
			font-size: $text-sm;
			color: $neutral-900;
			overflow-wrap: anywhere;
		}

		&__off {
			margin-left: auto;
			font-size: $text-xs;
			font-weight: $font-medium;
			color: $warning-700;
		}

		&__note {
			padding: $space-3 $space-2;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__foot {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			margin-top: $space-2;
			padding: $space-3 $space-2 $space-1;
			border-top: 1px solid $neutral-100;
		}

		&__error {
			font-size: $text-sm;
			color: $error-700;
		}

		&__notice {
			font-size: $text-sm;
			color: $neutral-600;
		}

		&__actions {
			display: flex;
			align-items: center;
			justify-content: space-between;
			gap: $space-3;
		}

		&__link {
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $primary-700;
			text-decoration: none;

			&:hover { text-decoration: underline; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}
		}
	}
</style>
