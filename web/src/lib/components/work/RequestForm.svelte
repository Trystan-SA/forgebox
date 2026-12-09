<script lang="ts">
	import { untrack } from 'svelte';
	import type { EntryForm } from '#lib/api/types';
	import {
		emptyValues,
		fieldsOf,
		imageProblem,
		readUpload,
		sizeLabel,
		submittable,
		type FieldValue,
		type Values
	} from '#lib/work/form';

	interface Props {
		form: EntryForm | null;
		entryId: string;
		onsend: (body: { text: string } | { fields: ReturnType<typeof fieldsOf> }) => Promise<boolean>;
		action?: string;
		note?: string;
		preset?: { values: Record<string, FieldValue>; text: string } | null;
	}

	let { form, entryId, onsend, action = 'Send', note = '', preset = null }: Props = $props();

	let text = $state('');
	let values = $state<Values>({});
	let names = $state<Record<string, string>>({});
	let sizes = $state<Record<string, number>>({});
	let problems = $state<Record<string, string>>({});
	let busy = $state(false);

	const fields = $derived(form?.fields ?? []);
	const ready = $derived(form && fields.length > 0 ? submittable(form, values) : text.trim() !== '');

	function reset() {
		text = '';
		values = form ? emptyValues(form) : {};
		names = {};
		sizes = {};
		problems = {};
	}

	$effect(() => {
		entryId;
		form;
		reset();
	});

	$effect(() => {
		if (!preset) return;
		const given = preset.values;
		const givenText = preset.text;
		untrack(() => {
			text = givenText;
			values = { ...(form ? emptyValues(form) : {}), ...given };
			names = {};
			sizes = {};
			problems = {};
		});
	});

	async function pick(key: string, event: Event & { currentTarget: HTMLInputElement }) {
		const file = event.currentTarget.files?.[0];
		if (!file) return;
		const problem = imageProblem(file);
		problems = { ...problems, [key]: problem ?? '' };
		if (problem) {
			event.currentTarget.value = '';
			values = { ...values, [key]: null };
			return;
		}
		try {
			values = { ...values, [key]: await readUpload(file) };
			names = { ...names, [key]: file.name };
			sizes = { ...sizes, [key]: file.size };
		} catch (err) {
			problems = { ...problems, [key]: err instanceof Error ? err.message : 'Image not read' };
		}
	}

	function clear(key: string) {
		values = { ...values, [key]: null };
		problems = { ...problems, [key]: '' };
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (busy || !ready) return;
		busy = true;
		const sent = await onsend(form && fields.length > 0 ? { fields: fieldsOf(form, values) } : { text });
		if (sent) reset();
		busy = false;
	}
</script>

<form class="request" onsubmit={submit}>
	<div class="request__fields">
	{#if form && fields.length > 0}
		{#each fields as field (field.key)}
			{@const id = `request-${field.key}`}
			<div class="request__field">
				<label for={id}>{field.label}{#if field.required}<span class="request__star" aria-hidden="true"> *</span>{/if}</label>
				{#if field.kind === 'text'}
					<input {id} required={field.required} disabled={busy} value={(values[field.key] as string | null) ?? ''} oninput={(e) => (values = { ...values, [field.key]: e.currentTarget.value })} />
				{:else if field.kind === 'long_text'}
					<textarea {id} rows="4" required={field.required} disabled={busy} value={(values[field.key] as string | null) ?? ''} oninput={(e) => (values = { ...values, [field.key]: e.currentTarget.value })}></textarea>
				{:else if field.kind === 'number'}
					<input {id} type="number" step="any" required={field.required} disabled={busy} value={(values[field.key] as string | null) ?? ''} oninput={(e) => (values = { ...values, [field.key]: e.currentTarget.value })} />
				{:else if field.kind === 'choice'}
					<select {id} required={field.required} disabled={busy} value={(values[field.key] as string | null) ?? ''} onchange={(e) => (values = { ...values, [field.key]: e.currentTarget.value })}>
						<option value="">Choose</option>
						{#each field.options as option (option)}
							<option value={option}>{option}</option>
						{/each}
					</select>
				{:else if values[field.key]}
					<div class="request__file">
						<span class="request__file-name">{names[field.key]}</span>
						<span class="request__file-size">{sizeLabel(sizes[field.key] ?? 0)}</span>
						<button type="button" class="request__file-clear" aria-label="Remove {names[field.key]}" onclick={() => clear(field.key)}>
							<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
						</button>
					</div>
				{:else}
					<input {id} type="file" accept="image/png,image/jpeg,image/gif,image/webp" disabled={busy} onchange={(e) => pick(field.key, e)} />
				{/if}
				{#if problems[field.key]}
					<p class="request__problem" role="alert">{problems[field.key]}</p>
				{/if}
			</div>
		{/each}
	{:else}
		<div class="request__field">
			<label for="request-text">Request</label>
			<textarea id="request-text" rows="4" bind:value={text} disabled={busy}></textarea>
		</div>
	{/if}
	</div>
	<div class="request__foot">
		<button type="submit" class="btn-primary" disabled={busy || !ready}>{action}</button>
		{#if note}
			<span class="request__note">{note}</span>
		{/if}
	</div>
</form>

<style lang="scss">
	.request {
		display: flex;
		flex-direction: column;
		gap: $space-3;
		min-height: 0;

		&__fields {
			display: flex;
			flex-direction: column;
			gap: $space-3;
			min-height: 0;
			overflow-y: auto;
			padding: 2px;
		}

		&__foot {
			display: flex;
			padding: 0 2px;
			align-items: center;
			gap: $space-3;
		}

		&__note {
			font-size: $text-xs;
			color: $neutral-500;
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

			input:not([type='file']),
			textarea,
			select {
				@include input-base;
			}

			textarea { resize: vertical; }
			input[type='file'] { font-size: $text-sm; max-width: 100%; }
		}

		&__star { color: $error-700; }

		&__file {
			display: flex;
			align-items: center;
			gap: $space-2;
			padding: $space-2;
			font-size: $text-sm;
			border: 1px solid $neutral-200;
			border-radius: $radius-md;
		}

		&__file-name { flex: 1 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: $neutral-800; }
		&__file-size { flex: 0 0 auto; color: $neutral-500; }

		&__file-clear {
			display: inline-flex;
			flex: 0 0 auto;
			width: 1.5rem;
			height: 1.5rem;
			padding: 0;
			align-items: center;
			justify-content: center;
			color: $neutral-500;
			background: transparent;
			border: none;
			border-radius: $radius-md;
			cursor: pointer;

			svg { width: 0.875rem; height: 0.875rem; }
			&:hover { color: $error-700; background: $error-50; }
			&:focus-visible { outline: 2px solid $primary-500; }
		}

		&__problem {
			margin: 0;
			font-size: $text-xs;
			color: $error-700;
		}
	}
</style>
