<script lang="ts">
	import { onMount } from 'svelte';
	import type { Factory, Skill } from '#lib/api/types';
	import { listFactories, listSkills, shareSkill } from '#lib/api/client';
	import EmptyState from '#lib/components/EmptyState.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import Spinner from '#lib/components/Spinner.svelte';
	import {
		FILTERS,
		filterCounts,
		filterSkills,
		scopeLabel,
		usageOf,
		usedInLabel,
		type Filter
	} from '#lib/skills/list';
	import { projectStore } from '#lib/stores/projects.svelte';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { failureMessage } from '#lib/work/errors';

	let skills = $state<Skill[]>([]);
	let factories = $state<Factory[]>([]);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let filter = $state<Filter>('all');
	let query = $state('');
	let sharing = $state<string | null>(null);

	const projectId = projectStore.selectedId ?? '';

	const counts = $derived(filterCounts(skills));
	const rows = $derived(
		filterSkills(skills, filter, query)
			.map((skill) => ({ skill, lines: usageOf(skill.id, factories).length }))
			.sort((a, b) => a.skill.name.localeCompare(b.skill.name))
	);

	onMount(load);

	async function load() {
		loading = true;
		error = null;
		try {
			[skills, factories] = await Promise.all([listSkills(projectId), listFactories(projectId)]);
		} catch (err) {
			error = failureMessage('Skills not loaded', err);
		} finally {
			loading = false;
		}
	}

	async function share(skill: Skill) {
		sharing = skill.id;
		try {
			const shared = await shareSkill(skill.id);
			skills = skills.map((s) => (s.id === skill.id ? { ...s, ...shared } : s));
		} catch (err) {
			pushToast(failureMessage('Skill not shared', err), 'error', 5000);
		} finally {
			sharing = null;
		}
	}
</script>

<div class="skills">
	<div class="skills__head">
		<h1 class="skills__title">Skills</h1>
		<a href="/skills/new" class="btn-primary">New skill</a>
	</div>

	{#if loading}
		<div class="skills__loading" role="status"><Spinner /><span>Loading</span></div>
	{:else if error}
		<LoadError message={error} onaction={load} />
	{:else if skills.length === 0}
		<EmptyState
			title="No skill yet"
			description="A skill is a set of instructions an agent follows when it fits the task."
		>
			{#snippet action()}
				<a href="/skills/new" class="btn-primary">New skill</a>
			{/snippet}
		</EmptyState>
	{:else}
		<div class="skills__bar">
			<div class="skills__filters" role="group" aria-label="Scope">
				{#each FILTERS as item (item.id)}
					<button
						type="button"
						class="skills__filter"
						aria-pressed={filter === item.id}
						onclick={() => (filter = item.id)}
					>
						{item.label} <span class="skills__count">{counts[item.id]}</span>
					</button>
				{/each}
			</div>
			<div class="skills__search">
				<label class="skills__label" for="skills-search">Search skills</label>
				<input id="skills-search" type="search" placeholder="Search" autocomplete="off" bind:value={query} />
			</div>
		</div>

		{#if rows.length === 0}
			<p class="skills__none">No skill matches.</p>
		{:else}
			<ul class="skills__list">
				<li class="skills__row skills__row--head" aria-hidden="true">
					<span>Name</span>
					<span>Scope</span>
					<span>Used in</span>
					<span></span>
				</li>
				{#each rows as { skill, lines } (skill.id)}
					<li class="skills__row">
						<a class="skills__main" href="/skills/{skill.id}">
							<span class="skills__name">{skill.name}</span>
							<span class="skills__desc">{skill.description}</span>
						</a>
						<span class="skills__scope skills__scope--{skill.scope}">{scopeLabel(skill)}</span>
						<span class="skills__used">{usedInLabel(skill, lines)}</span>
						<span class="skills__action">
							{#if skill.scope === 'personal'}
								<button
									type="button"
									class="btn-secondary skills__share"
									aria-label="Share {skill.name}"
									disabled={sharing === skill.id}
									onclick={() => share(skill)}
								>
									Share
								</button>
							{/if}
						</span>
					</li>
				{/each}
			</ul>
		{/if}
	{/if}
</div>

<style lang="scss">
	.skills {
		display: flex;
		flex-direction: column;
		gap: $space-6;
		max-width: 64rem;

		&__head {
			@include flex-between;
			flex-wrap: wrap;
			gap: $space-4;
		}

		&__head .btn-primary { white-space: nowrap; }

		&__title {
			font-size: $text-2xl;
			font-weight: $font-bold;
			color: $neutral-900;
		}

		&__loading {
			display: flex;
			align-items: center;
			gap: $space-2;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__bar {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			justify-content: space-between;
			gap: $space-3;
		}

		&__filters {
			display: flex;
			flex-wrap: wrap;
			gap: $space-1;
			padding: $space-1;
			background: $neutral-100;
			border-radius: $radius-xl;
		}

		&__filter {
			padding: $space-1 $space-3;
			font-size: $text-sm;
			font-weight: $font-medium;
			white-space: nowrap;
			color: $neutral-600;
			background: transparent;
			border: 0;
			border-radius: $radius-lg;
			cursor: pointer;

			&:hover { color: $neutral-900; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&[aria-pressed='true'] {
				color: $neutral-900;
				background: $neutral-0;
				box-shadow: $shadow-sm;
			}
		}

		&__count {
			color: $neutral-500;
			font-weight: $font-normal;
		}

		&__search {
			width: 100%;

			@include sm { width: 15rem; }

			input { @include input-base; }
		}

		&__label {
			position: absolute;
			left: -9999px;
		}

		&__none {
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__list {
			@include card;
			margin: 0;
			padding: 0;
			list-style: none;
			overflow: hidden;
		}

		&__row {
			display: flex;
			flex-wrap: wrap;
			gap: $space-2 $space-4;
			align-items: center;
			padding: $space-3 $space-4;
			border-bottom: 1px solid $neutral-100;

			&:last-child { border-bottom: 0; }

			&:hover:not(.skills__row--head) { background: $neutral-50; }

			@include md {
				display: grid;
				grid-template-columns: minmax(0, 3fr) 7rem 8rem 5rem;
				padding: $space-3 $space-5;
			}

			&--head {
				display: none;
				font-size: $text-xs;
				font-weight: $font-medium;
				color: $neutral-500;
				border-bottom: 1px solid $neutral-200;

				&:hover { background: transparent; }

				@include md { display: grid; }
			}
		}

		&__main {
			display: flex;
			flex-direction: column;
			gap: 2px;
			min-width: 0;
			flex: 1 1 100%;
			color: inherit;
			text-decoration: none;
			border-radius: $radius-md;

			@include md { flex: none; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&:hover .skills__name { text-decoration: underline; }
		}

		&__name {
			font-family: $font-mono;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-900;
			overflow-wrap: anywhere;
		}

		&__desc {
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__scope {
			justify-self: start;
			padding: 2px $space-3;
			font-size: $text-xs;
			font-weight: $font-medium;
			border-radius: $radius-full;

			&--project {
				color: $primary-700;
				background: $primary-50;
			}

			&--personal {
				color: $neutral-700;
				background: $neutral-100;
				border: 1px solid $neutral-300;
			}
		}

		&__used {
			font-size: $text-sm;
			color: $neutral-600;
		}

		&__action {
			display: flex;
			justify-content: flex-end;
			margin-left: auto;

			@include md { margin-left: 0; }
		}

		&__share {
			padding: $space-1 $space-3;
		}
	}
</style>
