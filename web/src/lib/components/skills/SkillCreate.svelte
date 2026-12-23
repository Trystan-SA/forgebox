<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import type { Skill } from '#lib/api/types';
	import { ApiError } from '#lib/api/error';
	import { createSkill } from '#lib/api/client';
	import MarkdownField from '#lib/components/MarkdownField.svelte';
	import {
		fieldOfRefusal,
		splitSkill,
		trimmed,
		validateDraft,
		type Field,
		type FieldErrors
	} from '#lib/skills/rules';
	import { projectStore } from '#lib/stores/projects.svelte';
	import { describeError, failureMessage } from '#lib/work/errors';

	interface Props {
		oncreated: (skill: Skill) => void;
		onback: () => void;
		initialName?: string;
	}

	let { oncreated, onback, initialName = '' }: Props = $props();

	let name = $state(untrack(() => initialName));
	let instructions = $state('');
	let submitted = $state(false);
	let remote = $state<FieldErrors>({});
	let formError = $state<string | null>(null);
	let saving = $state(false);
	let first = $state<HTMLInputElement | null>(null);

	const draft = $derived({ name, ...splitSkill(instructions) });
	const local = $derived(validateDraft(draft));
	const errors = $derived<FieldErrors>({ ...(submitted ? local : {}), ...remote });
	const instructionsError = $derived(errors.instructions ?? errors.description);

	onMount(() => first?.focus());

	function edit(field: Field) {
		if (remote[field]) remote = { ...remote, [field]: undefined };
		formError = null;
	}

	function keydown(event: KeyboardEvent) {
		if (event.key !== 'Escape' || event.defaultPrevented) return;
		event.preventDefault();
		onback();
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		submitted = true;
		remote = {};
		formError = null;
		if (Object.keys(local).length > 0) return;
		saving = true;
		try {
			const skill = await createSkill({
				project_id: projectStore.selectedId ?? '',
				scope: 'project',
				...trimmed(draft)
			});
			oncreated(skill);
		} catch (err) {
			const field = err instanceof ApiError ? fieldOfRefusal(err.status, err.serverMessage ?? null) : null;
			if (field) remote = { [field]: describeError(err) };
			else formError = failureMessage('Skill not created', err);
		} finally {
			saving = false;
		}
	}
</script>

<svelte:window onkeydown={keydown} />

<form class="create" onsubmit={submit} novalidate>
	<div class="create__head">
		<button type="button" class="create__back" aria-label="Back to skills" onclick={onback}>
			<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
				<path d="m15 18-6-6 6-6" />
			</svg>
		</button>
		<h3 class="create__title">New skill</h3>
	</div>

	<div class="create__field">
		<label for="new-skill-name">Name</label>
		<input
			id="new-skill-name"
			class="create__mono"
			type="text"
			autocomplete="off"
			spellcheck="false"
			placeholder="review-change"
			aria-invalid={errors.name ? 'true' : undefined}
			aria-describedby={errors.name ? 'new-skill-name-error' : undefined}
			bind:this={first}
			bind:value={name}
			oninput={() => edit('name')}
		/>
		{#if errors.name}
			<p class="create__error" id="new-skill-name-error" role="alert">{errors.name}</p>
		{/if}
	</div>

	<div class="create__field">
		<MarkdownField
			id="new-skill-instructions"
			label="Instructions"
			rows={7}
			value={instructions}
			invalid={Boolean(instructionsError)}
			describedby={instructionsError ? 'new-skill-instructions-error' : undefined}
			onchange={(text) => {
				instructions = text;
				edit('instructions');
			}}
		/>
		{#if instructionsError}
			<p class="create__error" id="new-skill-instructions-error" role="alert">{instructionsError}</p>
		{/if}
	</div>

	{#if formError}
		<p class="create__alert" role="alert">{formError}</p>
	{/if}

	<div class="create__actions">
		<button type="submit" class="btn-primary" disabled={saving}>
			{saving ? 'Creating' : 'Create and add'}
		</button>
	</div>
</form>

<style lang="scss">
	.create {
		display: flex;
		flex-direction: column;
		gap: $space-3;
		max-height: min(32rem, calc(100vh - #{$space-8}));
		padding: $space-3;
		overflow-y: auto;
		@include scrollbar-thin;

		&__head {
			display: flex;
			align-items: center;
			gap: $space-2;
		}

		&__back {
			@include flex-center;
			width: 1.75rem;
			height: 1.75rem;
			padding: 0;
			color: $neutral-600;
			background: transparent;
			border: 0;
			border-radius: $radius-lg;
			cursor: pointer;

			svg { width: 1rem; height: 1rem; }

			&:hover { background: $neutral-100; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 1px;
			}
		}

		&__title {
			font-size: $text-sm;
			font-weight: $font-semibold;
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

			input[aria-invalid='true'] { border-color: $solid-error-600; }
		}

		&__mono { font-family: $font-mono; }

		&__error {
			font-size: $text-xs;
			color: $error-700;
		}

		&__alert {
			padding: $space-2 $space-3;
			font-size: $text-sm;
			color: $error-700;
			background: $error-50;
			border: 1px solid $error-100;
			border-radius: $radius-lg;
		}

		&__actions {
			display: flex;
			align-items: center;
			justify-content: flex-end;
			gap: $space-2;
		}
	}
</style>
