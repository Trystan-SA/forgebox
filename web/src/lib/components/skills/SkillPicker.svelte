<script lang="ts">
	import { onMount } from 'svelte';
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

	const groups = $derived(pickerEntries(skills, taken, query, use));
	const flat = $derived(flatEntries(groups));
	const current = $derived(clampActive(active, flat.length));
	const activeId = $derived(current >= 0 ? optionId(flat[current].skill.id) : undefined);

	const WIDTH = 336;
	const MARGIN = 8;

	function position() {
		if (!anchor) return;
		const box = anchor.getBoundingClientRect();
		const left = Math.max(MARGIN, Math.min(box.left, window.innerWidth - WIDTH - MARGIN));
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

<div class="picker" role="dialog" aria-label={label} style={place} bind:this={root}>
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
	</div>

	<div class="picker__list" id="skill-picker-list" role="listbox" aria-label="Skills">
		{#each [['Project', groups.project], ['Personal', groups.personal]] as [title, entries] (title)}
			{#if (entries as Entry[]).length > 0}
				<div class="picker__group" role="presentation">{title}</div>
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
					>
						<span class="picker__text">
							<span class="picker__name">{entry.skill.name}</span>
							<span class="picker__desc">
								{entry.disabled ? 'Share it with the project to use it here.' : entry.skill.description}
							</span>
						</span>
						{#if entry.disabled}
							<span class="picker__share">Share and add</span>
						{/if}
					</div>
				{/each}
			{/if}
		{/each}
		{#if flat.length === 0}
			<p class="picker__none">{query.trim() === '' ? 'No skill to add.' : 'No skill matches.'}</p>
		{/if}
	</div>

	<p class="picker__hint">↑ ↓ to move · Enter to add · Esc to close</p>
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

		&__search {
			padding: $space-2;
			border-bottom: 1px solid $neutral-100;
		}

		&__label {
			position: absolute;
			left: -9999px;
		}

		&__input {
			@include input-base;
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
			border-bottom: 1px solid $neutral-100;

			&--active {
				background: $primary-50;
				box-shadow: inset 2px 0 0 $primary-600;
			}

			&--disabled {
				cursor: default;
				background: $neutral-50;

				.picker__name { color: $neutral-500; }
			}

			&--disabled.picker__option--active { background: $primary-50; }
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
		}

		&__share {
			flex-shrink: 0;
			padding: $space-1 $space-3;
			font-size: $text-xs;
			font-weight: $font-medium;
			color: $neutral-700;
			white-space: nowrap;
			background: $neutral-0;
			border: 1px solid $neutral-300;
			border-radius: $radius-lg;
		}

		&__none {
			padding: $space-4 $space-3;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__hint {
			padding: $space-2 $space-3;
			font-size: $text-xs;
			color: $neutral-500;
			background: $neutral-50;
			border-top: 1px solid $neutral-100;
		}
	}
</style>
