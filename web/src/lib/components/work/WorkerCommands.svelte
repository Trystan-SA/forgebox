<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { goto } from '$app/navigation';
	import { ApiError } from '#lib/api/error';
	import type { ProjectCommand } from '#lib/api/types';
	import { addCommand, listCommands, removeCommand, reviseCommand } from '#lib/api/client';
	import ConfirmModal from '#lib/components/ConfirmModal.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import ContextMenu, { type MenuItem } from '#lib/components/work/ContextMenu.svelte';
	import { runCommand, sessionStore } from '#lib/stores/sessions.svelte';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import {
		blankDraft,
		canSave,
		commandAgents,
		commandName,
		commandTitle,
		draftOf,
		draftText,
		INSTRUCTION_MAX,
		NAME_MAX,
		requestOf,
		runHint,
		savesOn,
		SHELL_MAX,
		textRows,
		type CommandDraft
	} from '#lib/work/commands';
	import { menuAnchor, type Point } from '#lib/work/contextMenu';
	import { failureMessage } from '#lib/work/errors';
	import { isReady } from '#lib/work/session';
	import { kindLabel } from '#lib/work/terminals';

	interface Props {
		unitId: string;
		projectId: string;
	}

	let { unitId, projectId }: Props = $props();

	let commands = $state<ProjectCommand[]>([]);
	let loadError = $state<string | null>(null);
	let open = $state(false);
	let editing = $state<ProjectCommand | null>(null);
	let draft = $state<CommandDraft>(blankDraft([]));
	let saveError = $state<string | null>(null);
	let saving = $state(false);
	let running = $state<string | null>(null);
	let menu = $state<{ at: Point; label: string; items: MenuItem[] } | null>(null);
	let pendingDelete = $state<ProjectCommand | null>(null);
	let deleting = $state(false);
	let root = $state<HTMLElement | null>(null);
	let trigger = $state<HTMLButtonElement | null>(null);
	let field = $state<HTMLTextAreaElement | null>(null);

	const session = $derived(sessionStore.byUnit[unitId] ?? null);
	const hint = $derived(runHint(session));
	const agents = $derived(
		commandAgents(isReady(session) ? (sessionStore.terminals[unitId]?.kinds ?? null) : null)
	);
	const choices = $derived(
		agents.includes(draft.agent) ? agents : [...agents, draft.agent]
	);

	onMount(load);

	async function load() {
		loadError = null;
		try {
			commands = await listCommands(projectId);
		} catch (err) {
			loadError = failureMessage('Commands not loaded', err);
		}
	}

	async function show(command: ProjectCommand | null) {
		if (command || editing || !canSave(draft)) {
			draft = command ? draftOf(command, agents) : blankDraft(agents);
		}
		editing = command;
		saveError = null;
		open = true;
		await tick();
		field?.focus();
	}

	async function choose(form: CommandDraft['form']) {
		draft.form = form;
		await tick();
		field?.focus();
	}

	function close() {
		open = false;
		trigger?.focus();
	}

	async function save() {
		if (saving || !canSave(draft)) return;
		saving = true;
		saveError = null;
		try {
			const saved = editing
				? await reviseCommand(projectId, editing.id, requestOf(draft))
				: await addCommand(projectId, requestOf(draft));
			commands = editing
				? commands.map((c) => (c.id === saved.id ? saved : c))
				: [...commands, saved];
			draft = blankDraft(agents);
			editing = null;
			close();
		} catch (err) {
			saveError = failureMessage('Not saved', err);
		} finally {
			saving = false;
		}
	}

	async function run(command: ProjectCommand) {
		running = command.id;
		try {
			const terminal = await runCommand(unitId, command.id);
			await goto(`/workbench?unit=${unitId}&terminal=${terminal.id}`);
		} catch (err) {
			pushToast(failureMessage(`${command.name} not run`, err), 'error', 5000);
			if (err instanceof ApiError && err.status === 404) await load();
		} finally {
			running = null;
		}
	}

	async function confirmDelete() {
		const command = pendingDelete;
		if (!command || deleting) return;
		deleting = true;
		try {
			await removeCommand(projectId, command.id);
			commands = commands.filter((c) => c.id !== command.id);
			if (editing?.id === command.id) {
				editing = null;
				draft = blankDraft(agents);
				open = false;
			}
		} catch (err) {
			pushToast(failureMessage(`${command.name} not deleted`, err), 'error', 5000);
			if (err instanceof ApiError && err.status === 404) await load();
		} finally {
			deleting = false;
			pendingDelete = null;
		}
	}

	function options(event: MouseEvent, command: ProjectCommand) {
		event.preventDefault();
		event.stopPropagation();
		const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
		menu = {
			at: menuAnchor(event, box),
			label: command.name,
			items: [
				{ label: 'Edit', onselect: () => void show(command) },
				{ label: 'Delete', danger: true, onselect: () => (pendingDelete = command) }
			]
		};
	}

	function keydown(event: KeyboardEvent) {
		if (event.key === 'Escape') {
			event.stopPropagation();
			close();
		}
	}

	function textKeydown(event: KeyboardEvent) {
		if (!savesOn(draft.form, event)) return;
		event.preventDefault();
		void save();
	}

	function outside(event: PointerEvent) {
		if (open && root && event.target instanceof Node && !root.contains(event.target)) open = false;
	}
</script>

<svelte:window onpointerdown={outside} />

<div class="cmds" bind:this={root}>
	{#if loadError}
		<LoadError message={loadError} onaction={load} />
	{:else}
		{#each commands as command (command.id)}
			<div
				class="cmds__command"
				role="group"
				aria-label={command.name}
				oncontextmenu={(event) => options(event, command)}
			>
				<button
					type="button"
					class="cmds__run"
					aria-label="Run {command.name}"
					title={hint ?? commandTitle(command)}
					disabled={hint !== null || running === command.id}
					onclick={() => run(command)}
				>
					<svg class="cmds__play" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5v14l11-7z" /></svg>
					<span class="cmds__name">{command.name}</span>
				</button>
				<button
					type="button"
					class="cmds__more"
					aria-haspopup="menu"
					aria-label="Options of {command.name}"
					title="Options"
					onclick={(event) => options(event, command)}
				>
					<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
						<circle cx="12" cy="5" r="1.75" /><circle cx="12" cy="12" r="1.75" /><circle cx="12" cy="19" r="1.75" />
					</svg>
				</button>
			</div>
		{/each}
		<button
			type="button"
			class="cmds__add"
			aria-haspopup="dialog"
			aria-expanded={open && editing === null}
			bind:this={trigger}
			onclick={() => (open && editing === null ? close() : show(null))}
		>
			<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
				<path d="M12 5v14M5 12h14" />
			</svg>
			Add a command
		</button>
	{/if}

	{#if open}
		<div
			class="cmds__panel"
			role="dialog"
			tabindex="-1"
			aria-label={editing ? `Edit ${editing.name}` : 'Add a command'}
			onkeydown={keydown}
		>
			<form
				class="cmds__form"
				onsubmit={(event) => {
					event.preventDefault();
					void save();
				}}
			>
				<div class="cmds__choice" role="radiogroup" aria-label="What runs">
					{#each [['shell', 'Shell command'], ['agent', 'Agent instruction']] as const as [form, label] (form)}
						<label class="cmds__option" class:cmds__option--on={draft.form === form}>
							<input
								type="radio"
								name="form-{unitId}"
								value={form}
								checked={draft.form === form}
								disabled={form === 'agent' && choices.length === 0}
								onchange={() => choose(form)}
							/>
							{label}
						</label>
					{/each}
				</div>

				{#if draft.form === 'shell'}
					<textarea
						class="cmds__text cmds__text--shell"
						aria-label="Shell command"
						placeholder="npm run dev"
						rows={textRows('shell', draft.shell)}
						maxlength={SHELL_MAX}
						spellcheck="false"
						autocapitalize="off"
						bind:this={field}
						bind:value={draft.shell}
						onkeydown={textKeydown}
					></textarea>
				{:else}
					<textarea
						class="cmds__text"
						aria-label="Agent instruction"
						placeholder="Start the database, then the API on port 8080."
						rows={textRows('agent', draft.instruction)}
						maxlength={INSTRUCTION_MAX}
						bind:this={field}
						bind:value={draft.instruction}
						onkeydown={textKeydown}
					></textarea>
					{#if choices.length > 1}
						<div class="cmds__field">
							<span class="cmds__label" id="agent-{unitId}">Agent</span>
							<div class="cmds__choice" role="radiogroup" aria-labelledby="agent-{unitId}">
								{#each choices as agent (agent)}
									<label class="cmds__option" class:cmds__option--on={draft.agent === agent}>
										<input type="radio" name="agent-{unitId}" value={agent} bind:group={draft.agent} />
										{kindLabel(agent)}
									</label>
								{/each}
							</div>
						</div>
					{/if}
				{/if}

				<div class="cmds__field">
					<label class="cmds__label" for="command-name-{unitId}">Name</label>
					<input
						id="command-name-{unitId}"
						class="cmds__input"
						type="text"
						autocomplete="off"
						maxlength={NAME_MAX}
						placeholder={commandName(draftText(draft))}
						bind:value={draft.name}
					/>
				</div>

				{#if saveError}
					<p class="cmds__error" role="alert">{saveError}</p>
				{/if}

				<button type="submit" class="btn-primary" disabled={saving || !canSave(draft)}>
					{editing ? 'Save' : 'Add'}
				</button>
			</form>
		</div>
	{/if}
</div>

{#if menu}
	<ContextMenu at={menu.at} items={menu.items} label={menu.label} onclose={() => (menu = null)} />
{/if}

<ConfirmModal
	open={pendingDelete !== null}
	title="Delete command"
	message={pendingDelete ? `Delete ${pendingDelete.name}? Every worker of this project loses it.` : ''}
	confirmLabel="Delete"
	variant="danger"
	busy={deleting}
	onConfirm={confirmDelete}
	onCancel={() => (pendingDelete = null)}
/>

<style lang="scss">
	.cmds {
		position: relative;
		display: flex;
		flex: 1 1 16rem;
		flex-wrap: wrap;
		align-items: center;
		gap: $space-2;
		min-width: 0;

		&__command {
			display: inline-flex;
			max-width: 100%;
			background: $neutral-0;
			border: 1px solid $neutral-300;
			border-radius: $radius-lg;
		}

		&__run,
		&__more,
		&__add {
			display: inline-flex;
			align-items: center;
			gap: $space-2;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-700;
			background: transparent;
			border: 0;
			cursor: pointer;
			transition: background $transition-fast;

			svg {
				flex-shrink: 0;
				width: 0.875rem;
				height: 0.875rem;
			}

			&:hover:not(:disabled) { background: $neutral-100; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&:disabled {
				opacity: 0.5;
				cursor: not-allowed;
			}
		}

		&__run {
			min-width: 0;
			padding: $space-1 $space-2 $space-1 $space-3;
			border-radius: $radius-lg 0 0 $radius-lg;
		}

		&__play { color: $primary-600; }

		&__name {
			max-width: 14rem;
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}

		&__more {
			padding: $space-1;
			color: $neutral-500;
			border-left: 1px solid $neutral-200;
			border-radius: 0 $radius-lg $radius-lg 0;
		}

		&__add {
			padding: $space-1 $space-3;
			background: $neutral-0;
			border: 1px solid $neutral-300;
			border-radius: $radius-lg;
			white-space: nowrap;

			&[aria-expanded='true'] { background: $neutral-100; }
		}

		&__form {
			display: flex;
			flex-direction: column;
			gap: $space-3;
		}

		&__panel {
			position: absolute;
			top: 100%;
			left: 0;
			z-index: 20;
			width: min(26rem, calc(100vw - #{$space-8}));
			margin-top: $space-2;
			padding: $space-4;
			background: $neutral-0;
			border: 1px solid $neutral-200;
			border-radius: $radius-xl;
			box-shadow: $shadow-lg;
		}

		&__choice {
			display: flex;
			gap: $space-1;
			padding: $space-1;
			background: $neutral-100;
			border-radius: $radius-lg;
		}

		&__option {
			position: relative;
			flex: 1;
			padding: $space-1 $space-2;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-600;
			text-align: center;
			border-radius: $radius-md;
			cursor: pointer;

			input {
				position: absolute;
				inset: 0;
				margin: 0;
				opacity: 0;
				cursor: inherit;
			}

			&:hover { color: $neutral-900; }

			&--on {
				color: $neutral-900;
				background: $neutral-0;
				box-shadow: $shadow-sm;
			}

			&:has(input:focus-visible) {
				outline: 2px solid $primary-500;
				outline-offset: 1px;
			}

			&:has(input:disabled) {
				opacity: 0.5;
				cursor: not-allowed;
			}
		}

		&__field {
			display: flex;
			flex-direction: column;
			gap: $space-1;
		}

		&__label {
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-700;
		}

		&__input { @include input-base; }

		&__text {
			@include input-base;
			resize: none;

			&--shell { font-family: $font-mono; }
		}

		&__error {
			margin: 0;
			padding: $space-3;
			font-size: $text-sm;
			color: $error-700;
			overflow-wrap: anywhere;
			background: $error-50;
			border: 1px solid $error-100;
			border-radius: $radius-lg;
		}
	}
</style>
