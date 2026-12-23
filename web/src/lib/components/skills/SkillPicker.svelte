<script lang="ts">
	import { onMount, tick } from 'svelte';
	import type { Skill } from '#lib/api/types';
	import {
		choose,
		clampActive,
		flatEntries,
		moveActive,
		optionId,
		pickerEntries,
		type Entry,
		type Outcome,
		type PickerUse
	} from '#lib/skills/picker';
	import { nameFromQuery } from '#lib/skills/rules';
	import SkillCreate from './SkillCreate.svelte';

	interface Props {
		skills: Skill[];
		taken: string[];
		use: PickerUse;
		label: string;
		busy?: boolean;
		anchor: HTMLElement | null;
		onchoose: (outcome: Outcome) => void;
		onclose: () => void;
	}

	let { skills, taken, use, label, busy = false, anchor, onchoose, onclose }: Props = $props();

	let query = $state('');
	let active = $state(0);
	let root = $state<HTMLElement | null>(null);
	let input = $state<HTMLInputElement | null>(null);
	let place = $state('');
	let creating = $state(false);

	const groups = $derived(pickerEntries(skills, taken, query, use));
	const flat = $derived(flatEntries(groups));
	const current = $derived(clampActive(active, flat.length));
	const titled = $derived(groups.project.length > 0 && groups.personal.length > 0);
	const activeId = $derived(current >= 0 ? optionId(flat[current].skill.id) : undefined);

	const LIST_WIDTH = 336;
	const CREATE_WIDTH = 416;
	const MARGIN = 8;

	function position() {
		if (!anchor) return;
		const box = anchor.getBoundingClientRect();
		const width = Math.min(creating ? CREATE_WIDTH : LIST_WIDTH, window.innerWidth - MARGIN * 2);
		const left = Math.max(MARGIN, Math.min(box.left, window.innerWidth - width - MARGIN));
		place = `top: ${box.bottom + MARGIN}px; left: ${left}px;`;
	}

	onMount(() => {
		position();
		input?.focus();
	});

	function keydown(event: KeyboardEvent) {
		if (event.key === 'Escape') {
			event.preventDefault();
			onclose();
		} else if (event.key === 'Enter') {
			event.preventDefault();
			if (!busy) pick(flat[current]);
		} else if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) {
			event.preventDefault();
			active = moveActive(current, event.key, flat.length);
		}
	}

	function startCreate() {
		creating = true;
		position();
	}

	async function backToList() {
		creating = false;
		position();
		await tick();
		input?.focus();
	}

	function created(skill: Skill) {
		onchoose({ kind: 'add', skill });
	}

	function pick(entry: Entry | undefined) {
		const outcome = choose(entry, use);
		if (outcome.kind !== 'none') onchoose(outcome);
	}

	function outside(event: PointerEvent) {
		if (root && event.target instanceof Node && !root.contains(event.target)) onclose();
	}

	function index(entry: Entry): number {
		return flat.indexOf(entry);
	}
</script>

<svelte:window onpointerdown={outside} onresize={onclose} />

<div
	class="picker"
	class:picker--wide={creating}
	role="dialog"
	aria-label={label}
	style={place}
	bind:this={root}
>
	{#if creating}
		<SkillCreate oncreated={created} onback={backToList} initialName={nameFromQuery(query)} />
	{:else}
	<div class="picker__search">
		<label class="picker__label" for="skill-picker-search">Search skills</label>
		<input
			id="skill-picker-search"
			class="picker__input"
			type="text"
			role="combobox"
			aria-expanded="true"
			aria-controls="skill-picker-list"
			aria-activedescendant={activeId}
			autocomplete="off"
			placeholder="Search skills"
			bind:this={input}
			bind:value={query}
			oninput={() => (active = 0)}
			onkeydown={keydown}
		/>
			<button
				type="button"
				class="picker__new"
				aria-label="New skill"
				title="New skill"
				onclick={startCreate}
			>
				<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
					<path d="M12 5v14M5 12h14" />
				</svg>
			</button>
	</div>

	<div class="picker__list" id="skill-picker-list" role="listbox" aria-label="Skills">
		{#each [['Project', groups.project], ['Personal', groups.personal]] as [title, entries] (title)}
			{#if (entries as Entry[]).length > 0}
				{#if titled}
					<div class="picker__group" role="presentation">{title}</div>
				{/if}
				{#each entries as Entry[] as entry (entry.skill.id)}
					<div
						id={optionId(entry.skill.id)}
						class="picker__option"
						class:picker__option--active={index(entry) === current}
						class:picker__option--disabled={entry.disabled}
						role="option"
						tabindex="-1"
						aria-selected={index(entry) === current}
						aria-disabled={entry.disabled}
						onmousedown={(event) => {
							event.preventDefault();
							if (!busy) pick(entry);
						}}
						onmousemove={() => (active = index(entry))}
					title={entry.disabled ? 'Shares it with the project, then adds it' : undefined}
					>
						<span class="picker__text">
							<span class="picker__name">{entry.skill.name}</span>
							<span class="picker__desc">{entry.skill.description}</span>
						</span>
						{#if entry.disabled}
							<span class="picker__share">Share</span>
						{/if}
					</div>
				{/each}
			{/if}
		{/each}
		{#if flat.length === 0}
			<p class="picker__none">{query.trim() === '' ? 'No skill to add.' : 'No skill matches.'}</p>
		{/if}
	</div>
	{/if}
</div>

<style lang="scss">
	.picker {
		font-weight: $font-normal;
		position: fixed;
		z-index: 40;
		width: min(21rem, calc(100vw - #{$space-4}));
		overflow: hidden;
		background: $neutral-0;
		border: 1px solid $neutral-200;
		border-radius: $radius-xl;
		box-shadow: $shadow-lg;

		&--wide { width: min(26rem, calc(100vw - #{$space-4})); }

		&__new {
			@include flex-center;
			flex-shrink: 0;
			width: 2.25rem;
			height: 2.25rem;
			padding: 0;
			color: $white;
			background: $solid-primary-600;
			border: 0;
			border-radius: $radius-lg;
			cursor: pointer;
			transition: background $transition-fast;

			svg { width: 1rem; height: 1rem; }

			&:hover { background: $solid-primary-700; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}
		}

		&__search {
			display: flex;
			align-items: center;
			gap: $space-2;
			padding: $space-2;
			border-bottom: 1px solid $neutral-100;
		}

		&__label {
			position: absolute;
			left: -9999px;
		}

		&__input {
			@include input-base;
			flex: 1;
			min-width: 0;
		}

		&__list {
			max-height: 18rem;
			overflow-y: auto;
			@include scrollbar-thin;
		}

		&__group {
			padding: $space-2 $space-3 $space-1;
			font-size: $text-xs;
			font-weight: $font-medium;
			color: $neutral-500;
		}

		&__option {
			display: flex;
			align-items: center;
			justify-content: space-between;
			gap: $space-3;
			padding: $space-2 $space-3;
			cursor: pointer;

			&--active {
				background: $primary-50;
				box-shadow: inset 2px 0 0 $primary-600;
			}

			&--disabled {
				cursor: default;
			}
		}

		&__text {
			display: flex;
			flex-direction: column;
			gap: 2px;
			min-width: 0;
		}

		&__name {
			font-family: $font-mono;
			font-size: $text-sm;
			color: $neutral-900;
			overflow-wrap: anywhere;
		}

		&__desc {
			font-size: $text-xs;
			color: $neutral-500;
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}

		&__share {
			flex-shrink: 0;
			font-size: $text-xs;
			font-weight: $font-medium;
			color: $primary-700;
		}

		&__none {
			padding: $space-4 $space-3;
			font-size: $text-sm;
			color: $neutral-500;
		}

	}
</style>
