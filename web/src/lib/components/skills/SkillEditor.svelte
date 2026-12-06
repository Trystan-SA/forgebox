<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import type { Factory, SkillDetail, SkillScope } from '#lib/api/types';
	import { ApiError } from '#lib/api/error';
	import {
		createSkill,
		deleteSkill,
		getSkill,
		listFactories,
		shareSkill,
		unshareSkill,
		updateSkill
	} from '#lib/api/client';
	import ConfirmModal from '#lib/components/ConfirmModal.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import Spinner from '#lib/components/Spinner.svelte';
	import { placesOf } from '#lib/skills/list';
	import {
		fieldOfRefusal,
		trimmed,
		validateDraft,
		type Field,
		type FieldErrors
	} from '#lib/skills/rules';
	import { deleteMessage, scopeChange } from '#lib/skills/scope';
	import { projectStore } from '#lib/stores/projects.svelte';
	import { describeError, failureMessage } from '#lib/work/errors';

	interface Props {
		id: string | null;
	}

	let { id }: Props = $props();

	let detail = $state<SkillDetail | null>(null);
	let factories = $state<Factory[]>([]);
	let loading = $state(true);
	let loadError = $state<string | null>(null);
	let name = $state('');
	let description = $state('');
	let instructions = $state('');
	let scope = $state<SkillScope>('personal');
	let submitted = $state(false);
	let remote = $state<FieldErrors>({});
	let scopeError = $state<string | null>(null);
	let formError = $state<string | null>(null);
	let saving = $state(false);
	let confirmDelete = $state(false);
	let deleting = $state(false);

	const projectName = $derived(
		projectStore.projects.find((p) => p.id === projectStore.selectedId)?.name ?? 'the project'
	);
	const lineCount = $derived(detail?.lines?.length ?? 0);
	const places = $derived(placesOf(detail?.lines ?? [], factories));
	const change = $derived(scopeChange(detail?.scope ?? scope, scope, lineCount));
	const local = $derived(validateDraft({ name, description, instructions }));
	const errors = $derived<FieldErrors>({
		...(submitted ? local : {}),
		...remote
	});

	onMount(load);

	async function load() {
		if (id === null) {
			loading = false;
			return;
		}
		loading = true;
		loadError = null;
		try {
			const [skill, all] = await Promise.all([getSkill(id), listFactories(projectStore.selectedId ?? '')]);
			factories = all;
			adopt(skill);
		} catch (err) {
			loadError = failureMessage('Skill not loaded', err);
		} finally {
			loading = false;
		}
	}

	function adopt(skill: SkillDetail) {
		detail = skill;
		name = skill.name;
		description = skill.description;
		instructions = skill.instructions;
		scope = skill.scope;
	}

	function edit(field: Field) {
		if (remote[field]) remote = { ...remote, [field]: undefined };
		formError = null;
	}

	function refuse(err: unknown, what: string) {
		if (err instanceof ApiError) {
			const field = fieldOfRefusal(err.status, err.serverMessage ?? null);
			if (field) {
				remote = { ...remote, [field]: describeError(err) };
				return;
			}
		}
		formError = failureMessage(what, err);
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		submitted = true;
		remote = {};
		formError = null;
		scopeError = null;
		if (Object.keys(local).length > 0) return;
		const draft = trimmed({ name, description, instructions });
		saving = true;
		try {
			if (detail === null) {
				await createSkill({ project_id: projectStore.selectedId ?? '', scope, ...draft });
			} else {
				await updateSkill(detail.id, draft);
				try {
					if (change.action === 'share') await shareSkill(detail.id);
					if (change.action === 'unshare') await unshareSkill(detail.id);
				} catch (err) {
					scopeError = failureMessage('Scope not changed', err);
					adopt({ ...(await getSkill(detail.id)) });
					return;
				}
			}
			await goto('/skills');
		} catch (err) {
			refuse(err, detail === null ? 'Skill not created' : 'Skill not saved');
		} finally {
			saving = false;
		}
	}

	async function remove() {
		if (detail === null) return;
		deleting = true;
		try {
			await deleteSkill(detail.id);
			await goto('/skills');
		} catch (err) {
			confirmDelete = false;
			formError = failureMessage('Skill not deleted', err);
		} finally {
			deleting = false;
		}
	}
</script>

<div class="editor">
	<nav class="editor__crumbs" aria-label="Breadcrumb">
		<a href="/skills">Skills</a>
		<span aria-hidden="true">/</span>
		<span aria-current="page">{detail?.name ?? 'New skill'}</span>
	</nav>

	{#if loading}
		<div class="editor__loading" role="status"><Spinner /><span>Loading</span></div>
	{:else if loadError}
		<LoadError message={loadError} onaction={load} />
	{:else}
		<div class="editor__body">
			<form class="editor__form" onsubmit={save} novalidate>
				<div class="editor__field">
					<label for="skill-name">Name</label>
					<input
						id="skill-name"
						class="editor__mono"
						type="text"
						autocomplete="off"
						spellcheck="false"
						aria-invalid={errors.name ? 'true' : undefined}
						aria-describedby={errors.name ? 'skill-name-error' : 'skill-name-help'}
						bind:value={name}
						oninput={() => edit('name')}
					/>
					{#if errors.name}
						<p class="editor__error" id="skill-name-error" role="alert">{errors.name}</p>
					{:else}
						<p class="editor__help" id="skill-name-help">
							Lowercase letters, digits and dashes. Agents call the skill by this name.
						</p>
					{/if}
				</div>

				<div class="editor__field">
					<label for="skill-description">When to use it</label>
					<input
						id="skill-description"
						type="text"
						autocomplete="off"
						placeholder="Review a change against the spec and the tests"
						aria-invalid={errors.description ? 'true' : undefined}
						aria-describedby={errors.description ? 'skill-description-error' : undefined}
						bind:value={description}
						oninput={() => edit('description')}
					/>
					{#if errors.description}
						<p class="editor__error" id="skill-description-error" role="alert">{errors.description}</p>
					{/if}
				</div>

				<div class="editor__field">
					<label for="skill-instructions">Instructions</label>
					<textarea
						id="skill-instructions"
						rows="10"
						aria-invalid={errors.instructions ? 'true' : undefined}
						aria-describedby={errors.instructions ? 'skill-instructions-error' : undefined}
						bind:value={instructions}
						oninput={() => edit('instructions')}
					></textarea>
					{#if errors.instructions}
						<p class="editor__error" id="skill-instructions-error" role="alert">{errors.instructions}</p>
					{/if}
				</div>

				<fieldset class="editor__scope" aria-describedby={scopeError ? 'skill-scope-error' : undefined}>
					<legend>Available to</legend>
					<label class="editor__choice">
						<input type="radio" name="scope" value="personal" bind:group={scope} />
						<span>
							<span class="editor__choice-title">Only me</span>
							<span class="editor__help">Personal. In your workbench, not in factory lines.</span>
						</span>
					</label>
					<label class="editor__choice">
						<input type="radio" name="scope" value="project" bind:group={scope} />
						<span>
							<span class="editor__choice-title">Everyone in {projectName}</span>
							<span class="editor__help">Project. In every workbench and in factory lines.</span>
						</span>
					</label>
					{#if scopeError}
						<p class="editor__error" id="skill-scope-error" role="alert">{scopeError}</p>
					{/if}
				</fieldset>

				{#if formError}
					<p class="editor__alert" role="alert">{formError}</p>
				{/if}

				<div class="editor__actions">
					<button type="submit" class="btn-primary" disabled={saving}>
						{saving ? 'Saving' : 'Save'}
					</button>
					{#if detail}
						<button type="button" class="editor__delete" disabled={saving} onclick={() => (confirmDelete = true)}>
							Delete
						</button>
					{/if}
				</div>
			</form>

			{#if detail}
				<aside class="editor__aside">
					<section class="editor__panel" aria-labelledby="skill-used">
						<h2 id="skill-used">Used in</h2>
						{#if detail.scope === 'personal'}
							<p class="editor__help">Only in your workbench.</p>
						{:else}
							{#each places as place}
								<a class="editor__place" href={place.href}>
									<span>Factory “{place.factoryName}”</span>
									<span class="editor__line">{place.lineName}</span>
								</a>
							{:else}
								<p class="editor__help">No line.</p>
							{/each}
							<p class="editor__help">Loaded in every worker on the workbench.</p>
						{/if}
					</section>
					{#if change.warning}
						<p class="editor__warning" role="status">{change.warning}</p>
					{/if}
				</aside>
			{/if}
		</div>
	{/if}
</div>

<ConfirmModal
	open={confirmDelete}
	title="Delete skill"
	message={detail ? deleteMessage(detail, lineCount) : ''}
	confirmLabel="Delete"
	variant="danger"
	busy={deleting}
	onConfirm={remove}
	onCancel={() => (confirmDelete = false)}
/>

<style lang="scss">
	.editor {
		display: flex;
		flex-direction: column;
		gap: $space-6;
		max-width: 64rem;

		&__crumbs {
			display: flex;
			align-items: center;
			gap: $space-2;
			font-size: $text-sm;
			color: $neutral-500;

			a {
				color: $primary-700;
				text-decoration: none;

				&:hover { text-decoration: underline; }

				&:focus-visible {
					outline: 2px solid $primary-500;
					outline-offset: 2px;
				}
			}

			[aria-current='page'] {
				color: $neutral-900;
				font-weight: $font-medium;
				overflow-wrap: anywhere;
			}
		}

		&__loading {
			display: flex;
			align-items: center;
			gap: $space-2;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__body {
			display: flex;
			flex-wrap: wrap;
			gap: $space-6;
			align-items: flex-start;
		}

		&__form {
			@include card;
			flex: 999 1 26rem;
			display: flex;
			flex-direction: column;
			gap: $space-5;
			min-width: 0;
			padding: $space-6;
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

			input,
			textarea {
				@include input-base;
			}

			textarea {
				resize: vertical;
				font-family: $font-mono;
				font-size: $text-sm;
			}

			input[aria-invalid='true'],
			textarea[aria-invalid='true'] {
				border-color: $error-600;
			}
		}

		&__mono { font-family: $font-mono; }

		&__help {
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__error {
			font-size: $text-sm;
			color: $error-700;
		}

		&__alert {
			padding: $space-3;
			font-size: $text-sm;
			color: $error-700;
			background: $error-50;
			border: 1px solid $error-100;
			border-radius: $radius-lg;
		}

		&__scope {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			margin: 0;
			padding: 0;
			border: 0;

			legend {
				margin-bottom: $space-2;
				font-size: $text-sm;
				font-weight: $font-medium;
				color: $neutral-700;
			}
		}

		&__choice {
			display: flex;
			align-items: flex-start;
			gap: $space-3;
			padding: $space-3;
			border: 1px solid $neutral-200;
			border-radius: $radius-lg;
			cursor: pointer;

			&:hover { background: $neutral-50; }

			&:has(input:checked) {
				background: $primary-50;
				border-color: $primary-600;
			}

			&:has(input:focus-visible) {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			input { margin-top: 3px; }

			> span {
				display: flex;
				flex-direction: column;
				gap: 2px;
			}
		}

		&__choice-title {
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-900;
		}

		&__actions {
			display: flex;
			align-items: center;
			justify-content: space-between;
			gap: $space-3;
		}

		&__delete {
			padding: $space-2 $space-4;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $error-700;
			background: transparent;
			border: 0;
			border-radius: $radius-lg;
			cursor: pointer;

			&:hover:not(:disabled) { background: $error-50; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&:disabled { opacity: 0.5; cursor: not-allowed; }
		}

		&__aside {
			flex: 1 1 16rem;
			display: flex;
			flex-direction: column;
			gap: $space-4;
			min-width: 0;
		}

		&__panel {
			@include card;
			display: flex;
			flex-direction: column;
			gap: $space-2;
			padding: $space-4;

			h2 {
				font-size: $text-sm;
				font-weight: $font-semibold;
				color: $neutral-900;
			}
		}

		&__place {
			display: flex;
			align-items: center;
			justify-content: space-between;
			gap: $space-3;
			padding: $space-2 $space-3;
			font-size: $text-sm;
			color: $neutral-700;
			text-decoration: none;
			background: $neutral-50;
			border-radius: $radius-lg;

			&:hover { background: $neutral-100; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}
		}

		&__line {
			font-weight: $font-medium;
			color: $neutral-900;
		}

		&__warning {
			padding: $space-3;
			font-size: $text-sm;
			color: $warning-700;
			background: $warning-50;
			border: 1px solid $warning-100;
			border-radius: $radius-lg;
		}
	}
</style>
