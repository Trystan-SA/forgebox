<script lang="ts">
	import type { EntryForm } from '#lib/api/types';
	import {
		FIELD_KINDS,
		MAX_FIELDS,
		fieldProblem,
		optionsText,
		withFieldAdded,
		withFieldEdited,
		withFieldLabelled,
		withFieldMoved,
		withFieldRemoved,
		withOptionsText
	} from '#lib/work/form';
	import type { FormFieldKind } from '#lib/api/types';

	interface Props {
		form: EntryForm | null;
		onchange: (form: EntryForm | null) => void;
	}

	let { form, onchange }: Props = $props();

	const fields = $derived(form?.fields ?? []);

	function add(event: Event & { currentTarget: HTMLSelectElement }) {
		const kind = event.currentTarget.value as FormFieldKind;
		event.currentTarget.value = '';
		if (kind) onchange(withFieldAdded(form, kind));
	}

	function removed(index: number) {
		const next = withFieldRemoved(form ?? { fields: [] }, index);
		onchange(next.fields.length === 0 ? null : next);
	}
</script>

<section class="form-editor" aria-label="Form">
	<h3 class="form-editor__title">Form</h3>
	{#if fields.length === 0}
		<p class="form-editor__note">No field: the request is one free text.</p>
	{:else if form}
		<ol class="form-editor__list">
			{#each fields as field, index (field.key)}
				{@const problem = fieldProblem(field)}
				<li class="field" class:field--bad={problem !== null}>
					<div class="field__head">
						<input
							class="field__label"
							aria-label="Field label"
							aria-invalid={problem !== null}
							value={field.label}
							oninput={(event) => onchange(withFieldLabelled(form, index, event.currentTarget.value))}
						/>
						<div class="field__tools">
							<button
								type="button"
								class="field__tool"
								aria-label="Move {field.label} up"
								disabled={index === 0}
								onclick={() => onchange(withFieldMoved(form, index, -1))}
							>
								<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 15l6-6 6 6" /></svg>
							</button>
							<button
								type="button"
								class="field__tool"
								aria-label="Move {field.label} down"
								disabled={index === fields.length - 1}
								onclick={() => onchange(withFieldMoved(form, index, 1))}
							>
								<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 9l6 6 6-6" /></svg>
							</button>
							<button
								type="button"
								class="field__tool field__tool--remove"
								aria-label="Remove {field.label}"
								onclick={() => removed(index)}
							>
								<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
							</button>
						</div>
					</div>

					<div class="field__row">
						<select
							aria-label="Field type"
							value={field.kind}
							onchange={(event) =>
								onchange(withFieldEdited(form, index, { kind: event.currentTarget.value as FormFieldKind }))}
						>
							{#each FIELD_KINDS as k (k.kind)}
								<option value={k.kind}>{k.label}</option>
							{/each}
						</select>
						<label class="field__required">
							<input
								type="checkbox"
								checked={field.required}
								onchange={(event) => onchange(withFieldEdited(form, index, { required: event.currentTarget.checked }))}
							/>
							<span>Required</span>
						</label>
					</div>

					{#if field.kind === 'choice'}
						<textarea
							rows="3"
							aria-label="Choices"
							placeholder="bug&#10;idea"
							value={optionsText(field)}
							oninput={(event) => onchange(withOptionsText(form, index, event.currentTarget.value))}
						></textarea>
						<p class="field__note">One choice per line.</p>
					{/if}

					{#if problem}
						<p class="field__problem" role="alert">{problem}</p>
					{/if}
				</li>
			{/each}
		</ol>
	{/if}

	<select
		class="form-editor__add"
		aria-label="Add a field"
		disabled={fields.length >= MAX_FIELDS}
		onchange={add}
	>
		<option value="">Add a field</option>
		{#each FIELD_KINDS as k (k.kind)}
			<option value={k.kind}>{k.label}</option>
		{/each}
	</select>
</section>

<style lang="scss">
	.form-editor {
		display: flex;
		flex-direction: column;
		gap: $space-2;

		&__title {
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-700;
		}

		&__note {
			margin: 0;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__list {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			margin: 0;
			padding: 0;
			list-style: none;
		}

		&__add { @include input-base; }
	}

	.field {
		display: flex;
		flex-direction: column;
		gap: $space-2;
		padding: $space-3;
		border: 1px solid $neutral-200;
		border-radius: $radius-lg;

		&--bad { border-color: $error-100; }

		&__head {
			display: flex;
			align-items: center;
			gap: $space-1;
		}

		&__label {
			@include input-base;
			flex: 1 1 auto;
			min-width: 0;
			font-weight: $font-medium;
		}

		&__tools {
			display: flex;
			flex: 0 0 auto;
		}

		&__tool {
			display: inline-flex;
			align-items: center;
			justify-content: center;
			width: 1.75rem;
			height: 1.75rem;
			padding: 0;
			color: $neutral-500;
			background: transparent;
			border: none;
			border-radius: $radius-md;
			cursor: pointer;

			svg { width: 1rem; height: 1rem; }

			&:hover:not(:disabled) { color: $neutral-800; background: $neutral-100; }
			&:focus-visible { outline: 2px solid $primary-500; }
			&:disabled { opacity: 0.35; cursor: not-allowed; }

			&--remove:hover:not(:disabled) { color: $error-700; background: $error-50; }
		}

		&__row {
			display: flex;
			align-items: center;
			justify-content: space-between;
			gap: $space-2;

			select { @include input-base; flex: 1 1 auto; min-width: 0; }
		}

		&__required {
			display: flex;
			align-items: center;
			gap: $space-1;
			flex: 0 0 auto;
			font-size: $text-sm;
			color: $neutral-700;
			cursor: pointer;

			input { accent-color: $primary-600; }
		}

		textarea {
			@include input-base;
			resize: vertical;
		}

		&__note {
			margin: 0;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__problem {
			margin: 0;
			font-size: $text-xs;
			color: $error-700;
		}
	}
</style>
