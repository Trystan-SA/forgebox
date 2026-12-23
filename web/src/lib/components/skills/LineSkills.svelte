<script lang="ts">
	import type { LineSkill, Skill } from '#lib/api/types';
	import type { Outcome } from '#lib/skills/picker';
	import SkillPicker from './SkillPicker.svelte';

	interface Props {
		line: string;
		skills: LineSkill[];
		available: Skill[];
		busy: boolean;
		status: { kind: 'saved' | 'error'; message: string } | null;
		onadd: (skill: Skill, share: boolean) => void;
		onremove: (skill: LineSkill) => void;
	}

	let { line, skills, available, busy, status, onadd, onremove }: Props = $props();

	let open = $state(false);
	let trigger = $state<HTMLButtonElement | null>(null);

	function choose(outcome: Outcome) {
		if (outcome.kind === 'none') return;
		onadd(outcome.skill, outcome.kind === 'share-and-add');
		close();
	}

	function close() {
		open = false;
		trigger?.focus();
	}
</script>

<div class="skills">
	<ul class="skills__chips" aria-label="Skills of {line}">
		{#each skills as skill (skill.id)}
			<li class="skills__chip" title={skill.description}>
				<span class="skills__name">{skill.name}</span>
				<button
					type="button"
					class="skills__remove"
					aria-label="Remove {skill.name}"
					disabled={busy}
					onclick={() => onremove(skill)}
				>
					<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
						<path d="M6 6l12 12M18 6L6 18" />
					</svg>
				</button>
			</li>
		{/each}
		<li>
			<button
				type="button"
				class="skills__add"
				aria-haspopup="dialog"
				aria-expanded={open}
				disabled={busy}
				bind:this={trigger}
				onclick={() => (open = !open)}
			>
				+ Skill
			</button>
		</li>
	</ul>

	{#if status}
		<p class="skills__status skills__status--{status.kind}" role={status.kind === 'error' ? 'alert' : 'status'}>
			{status.message}
		</p>
	{:else if busy}
		<p class="skills__status" role="status">Saving</p>
	{/if}

	{#if open}
		<SkillPicker
			skills={available}
			taken={skills.map((s) => s.id)}
			use="factory"
			label="Add a skill to {line}"
			{busy}
			anchor={trigger}
			onchoose={choose}
			onclose={close}
		/>
	{/if}
</div>

<style lang="scss">
	.skills {
		font-weight: $font-normal;
		position: relative;
		display: flex;
		flex-direction: column;
		gap: $space-2;
		min-width: 0;

		&__chips {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: $space-1;
			margin: 0;
			padding: 0;
			list-style: none;
		}

		&__chip {
			display: inline-flex;
			align-items: center;
			gap: $space-1;
			min-width: 0;
			padding: 2px 2px 2px $space-3;
			background: $neutral-100;
			border: 1px solid $neutral-200;
			border-radius: $radius-full;
		}

		&__name {
			font-family: $font-mono;
			font-size: $text-xs;
			color: $neutral-700;
			overflow-wrap: anywhere;
		}

		&__remove {
			@include flex-center;
			width: 1.25rem;
			height: 1.25rem;
			padding: 0;
			color: $neutral-600;
			background: transparent;
			border: 0;
			border-radius: $radius-full;
			cursor: pointer;

			svg { width: 0.75rem; height: 0.75rem; }

			&:hover:not(:disabled) {
				color: $error-700;
				background: $error-50;
			}

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 1px;
			}

			&:disabled { opacity: 0.5; cursor: not-allowed; }
		}

		&__add {
			padding: 2px $space-3;
			font-size: $text-xs;
			font-weight: $font-medium;
			color: $neutral-700;
			background: $neutral-0;
			border: 1px dashed $neutral-400;
			border-radius: $radius-full;
			cursor: pointer;
			transition: background $transition-fast, border-color $transition-fast;

			&:hover:not(:disabled) {
				background: $neutral-50;
				border-color: $neutral-600;
			}

			&[aria-expanded='true'] {
				color: $primary-700;
				border-color: $solid-primary-600;
			}

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&:disabled { opacity: 0.5; cursor: not-allowed; }
		}

		&__status {
			font-size: $text-xs;
			color: $neutral-500;

			&--error { color: $error-700; }
			&--saved { color: $success-700; }
		}
	}
</style>
