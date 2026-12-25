<script lang="ts">
	import { untrack } from 'svelte';
	import type {
		EntryForm,
		FactoryEntry,
		FactoryExit,
		FactoryLine,
		FormUpload,
		HarnessInfo,
		HarnessKind,
		LineSkill,
		Router,
		RouterMode,
		Skill
	} from '#lib/api/types';
	import {
		MAX_ENTRY_NAME,
		MAX_LINE_BODY,
		entryProblem,
		kindLabel,
		lineProblem
	} from '#lib/work/draft';
	import { ICONS, type IconKey } from '#lib/work/icons';
	import type { Pick } from '#lib/work/canvas';
	import { reasonLabel, type Status } from '#lib/work/flow';
	import RequestForm from '#lib/components/work/RequestForm.svelte';
	import FormEditor from '#lib/components/work/FormEditor.svelte';
	import RouterEditor from '#lib/components/work/RouterEditor.svelte';
	import AgentPicker from '#lib/components/work/AgentPicker.svelte';
	import MarkdownField from '#lib/components/MarkdownField.svelte';
	import {
		PANEL_DEFAULT,
		clampPanel,
		draggedPanel,
		panelLimit,
		steppedPanel,
		storedPanel,
		PANEL_MIN
	} from '#lib/work/panel';
	import LineSkills from '#lib/components/skills/LineSkills.svelte';

	export type Target =
		| { kind: 'entry'; entry: FactoryEntry }
		| {
				kind: 'line';
				line: FactoryLine;
				locked: boolean;
				stored: boolean;
				busy: boolean;
				status: { kind: 'saved' | 'error'; message: string } | null;
		  }
		| { kind: 'exit'; exit: FactoryExit };

	interface Props {
		target: Target;
		naming: string | null;
		onnamed: () => void;
		skills: Skill[];
		harnesses: HarnessInfo[];
		status: Status;
		onreceive: ((body: { text: string } | { fields: Record<string, string | FormUpload> }) => Promise<boolean>) | null;
		others: { id: string; name: string }[];
		onedit: (
			lineId: string,
			patch: { name?: string; body?: string; harness?: HarnessKind | null; model?: string; router?: Router }
		) => void;
		onmode: (lineId: string, mode: RouterMode) => void;
		onform: (entryId: string, form: EntryForm | null) => void;
		onexitagent: (exitId: string, patch: { harness?: HarnessKind | null; model?: string; body?: string }) => void;
		onrename: (pick: Pick, name: string) => void;
		onremove: (pick: Pick) => void;
		onaddskill: (lineId: string, skill: Skill, share: boolean) => void;
		onremoveskill: (lineId: string, skill: LineSkill) => void;
		onclose: () => void;
	}

	let {
		target,
		naming,
		onnamed,
		skills,
		harnesses,
		onreceive,
		others,
		onmode,
		onform,
		onexitagent,
		status,
		onedit,
		onrename,
		onremove,
		onaddskill,
		onremoveskill,
		onclose
	}: Props = $props();

	const LINE_TITLES = { workflow: 'Workflow', script: 'Script', agent: 'AI agent', router: 'Router' } as const;
	const agentic = $derived(
		target.kind === 'line' &&
			(target.line.kind === 'agent' || (target.line.kind === 'router' && target.line.router?.mode === 'agent'))
	);
	const instructed = $derived(
		target.kind === 'line' && (agentic || target.line.kind === 'script')
	);
	const lineIssue = $derived(target.kind === 'line' ? lineProblem(target.line) : null);
	const ISSUES = {
		name: 'Name required',
		'name-long': `At most ${MAX_ENTRY_NAME} characters`,
		harness: 'Choose a harness',
		'body-long': `At most ${MAX_LINE_BODY} characters`,
		routes: 'A route is incomplete'
	} as const;

	const key = $derived<IconKey>(
		target.kind === 'line' ? target.line.kind : target.kind === 'entry' ? target.entry.kind : target.exit.kind
	);
	const title = $derived(
		target.kind === 'line'
			? LINE_TITLES[target.line.kind]
			: target.kind === 'entry'
				? kindLabel(target.entry.kind)
				: kindLabel(target.exit.kind)
	);
	const subtitle = $derived(
		target.kind === 'line' ? (target.line.name || 'Missing workflow') : target.kind === 'entry' ? 'Input' : 'Output'
	);
	const node = $derived(target.kind === 'entry' ? target.entry : target.kind === 'exit' ? target.exit : null);
	const problem = $derived(node ? entryProblem(node.name) : null);

	const WIDTH_KEY = 'forgebox_panel_width';

	let viewport = $state(typeof window === 'undefined' ? 1280 : window.innerWidth);
	let wanted = $state(
		storedPanel(typeof localStorage === 'undefined' ? null : localStorage.getItem(WIDTH_KEY), untrack(() => viewport))
	);
	let grip: { x: number; width: number } | null = null;
	let dragging = $state(false);

	const width = $derived(clampPanel(wanted, viewport));

	function remember() {
		localStorage.setItem(WIDTH_KEY, String(width));
	}

	function gripdown(event: PointerEvent) {
		if (event.button !== 0) return;
		event.preventDefault();
		event.currentTarget instanceof HTMLElement && event.currentTarget.setPointerCapture(event.pointerId);
		grip = { x: event.clientX, width };
		dragging = true;
	}

	function gripmove(event: PointerEvent) {
		if (!grip) return;
		wanted = draggedPanel(grip.width, grip.x, event.clientX, viewport);
	}

	function gripup() {
		if (!grip) return;
		grip = null;
		dragging = false;
		remember();
	}

	function gripkey(event: KeyboardEvent) {
		const next = steppedPanel(width, event.key, viewport);
		if (next === width && !['Home', 'End'].includes(event.key)) return;
		event.preventDefault();
		wanted = next;
		remember();
	}

	function gripreset() {
		wanted = PANEL_DEFAULT;
		remember();
	}

	let renaming = $state(false);
	const renamable = $derived(target.kind !== 'line' || target.line.kind !== 'workflow');
	const current = $derived(target.kind === 'line' ? target.line.name : (node?.name ?? ''));
	const nameIssue = $derived(
		target.kind === 'line' ? lineIssue === 'name' || lineIssue === 'name-long' : problem !== null
	);

	const identity = $derived(pickOf().id);

	$effect(() => {
		const opened = identity;
		untrack(() => {
			renaming = renamable && naming === opened;
			if (renaming) onnamed();
		});
	});

	function finishRename() {
		if (!renaming) return;
		renaming = false;
	}

	function focusSelect(input: HTMLInputElement) {
		input.focus();
		input.select();
	}

	function rename(name: string) {
		if (target.kind === 'line') onedit(target.line.automation_id, { name });
		else onrename(pickOf(), name);
	}

	function pickOf(): Pick {
		if (target.kind === 'line') return { kind: 'line', id: target.line.automation_id };
		if (target.kind === 'entry') return { kind: 'entry', id: target.entry.id };
		return { kind: 'exit', id: target.exit.id };
	}
</script>

<svelte:window bind:innerWidth={viewport} />

<aside
	class="panel"
	class:panel--dragging={dragging}
	aria-label="Node options"
	style:width="{width}px"
	style:flex-basis="{width}px"
>
	<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
	<div
		class="panel__grip"
		role="separator"
		aria-orientation="vertical"
		aria-label="Resize panel"
		aria-valuemin={PANEL_MIN}
		aria-valuemax={panelLimit(viewport)}
		aria-valuenow={width}
		tabindex="0"
		onpointerdown={gripdown}
		onpointermove={gripmove}
		onpointerup={gripup}
		onpointercancel={gripup}
		onkeydown={gripkey}
		ondblclick={gripreset}
	></div>
	<header class="panel__head">
		<svg class="panel__icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
			<path d={ICONS[key]} />
		</svg>
		<div class="panel__titles">
			<span class="panel__kind">{title}</span>
			{#if renaming}
				<input
					class="panel__rename"
					aria-label="Name"
					value={current}
					maxlength={MAX_ENTRY_NAME * 2}
					aria-invalid={nameIssue}
					use:focusSelect
					oninput={(event) => rename(event.currentTarget.value)}
					onblur={finishRename}
					onkeydown={(event) => {
						if (event.key === 'Enter' || event.key === 'Escape') {
							event.preventDefault();
							event.stopPropagation();
							finishRename();
						}
					}}
				/>
			{:else}
				<h2 class="panel__title">{subtitle}</h2>
			{/if}
		</div>
		{#if renamable && !renaming}
			<button type="button" class="panel__close" aria-label="Rename" onclick={() => (renaming = true)}>
				<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
					<path d="M4 20h4l10.5-10.5a2.1 2.1 0 0 0-3-3L5 17v3zM13.5 6.5l3 3" />
				</svg>
			</button>
		{/if}
		<button type="button" class="panel__close" aria-label="Close options" onclick={onclose}>
			<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
				<path d="M6 6l12 12M18 6L6 18" />
			</svg>
		</button>
	</header>

	<div class="panel__body">
		{#if !status.active}
			<p class="panel__flow panel__flow--idle">Idle · {reasonLabel(status.reason)}</p>
		{/if}
		{#if nameIssue}
			<p class="panel__problem" role="alert">
				{target.kind === 'line'
					? ISSUES[lineIssue as 'name' | 'name-long']
					: problem === 'too-long'
						? `At most ${MAX_ENTRY_NAME} characters`
						: 'Name required'}
			</p>
		{/if}

		{#if target.kind === 'entry' && onreceive}
			<RequestForm form={target.entry.form} entryId={target.entry.id} onsend={onreceive} />
		{/if}

		{#if target.kind === 'exit' && target.exit.kind === 'pull_request'}
			<div class="panel__field">
				<span class="panel__label">Model</span>
				<AgentPicker
					{harnesses}
					harness={target.exit.harness}
					model={target.exit.model}
					onchange={(choice) => onexitagent(target.exit.id, choice)}
				/>
			</div>
			<div class="panel__field">
				<MarkdownField
					id="exit-body"
					label="Instruction"
					placeholder="Reject the changes if a test is missing. Describe them as: Why, What, How to test."
					value={target.exit.body}
					invalid={target.exit.body.length > MAX_LINE_BODY}
					describedby="exit-body-hint"
					onchange={(body) => onexitagent(target.exit.id, { body })}
				/>
				{#if target.exit.body.length > MAX_LINE_BODY}
					<p class="panel__problem" id="exit-body-hint" role="alert">{ISSUES['body-long']}</p>
				{:else}
					<p class="panel__note" id="exit-body-hint">How to write the pull request, or when to reject. Empty, it never rejects.</p>
				{/if}
			</div>
		{/if}

		{#if target.kind === 'entry' && target.entry.kind === 'manual'}
			<FormEditor form={target.entry.form} onchange={(form) => onform(target.entry.id, form)} />
		{/if}

		{#if target.kind === 'line' && target.line.kind !== 'workflow'}
			{#if target.line.kind === 'router' && target.line.router}
				<RouterEditor
					router={target.line.router}
					{others}
					onchange={(router) => onedit(target.line.automation_id, { router })}
					onmode={(mode) => onmode(target.line.automation_id, mode)}
				/>
			{/if}

			{#if agentic}
				<div class="panel__field">
					<span class="panel__label">Model</span>
					<AgentPicker
						{harnesses}
						harness={target.line.harness}
						model={target.line.model}
						invalid={lineIssue === 'harness'}
						onchange={(choice) => onedit(target.line.automation_id, choice)}
					/>
				</div>
			{/if}

			{#if instructed && target.line.kind === 'script'}
			<div class="panel__field">
				<label for="line-body">Script</label>
				<textarea
					id="line-body"
					class="panel__code panel__code--mono"
					rows={12}
					spellcheck={false}
					value={target.line.body}
					aria-invalid={lineIssue === 'body-long'}
					oninput={(event) => onedit(target.line.automation_id, { body: event.currentTarget.value })}
				></textarea>
			</div>
			{:else if instructed}
			<div class="panel__field">
				<MarkdownField
					id="line-body"
					label="Instruction"
					value={target.line.body}
					invalid={lineIssue === 'body-long'}
					onchange={(body) => onedit(target.line.automation_id, { body })}
				/>
			</div>
			{/if}

			{#if lineIssue}
				<p class="panel__problem" role="alert">{ISSUES[lineIssue]}</p>
			{/if}
		{/if}

		{#if target.kind === 'line'}
			<div class="panel__field">
				<span class="panel__label">Skills</span>
				{#if target.stored}
					<LineSkills
						line={target.line.name}
						skills={target.line.skills ?? []}
						available={skills}
						busy={target.busy}
						status={target.status}
						onadd={(skill, share) => onaddskill(target.line.automation_id, skill, share)}
						onremove={(skill) => onremoveskill(target.line.automation_id, skill)}
					/>
				{:else}
					<p class="panel__note">Save the factory to add skills.</p>
				{/if}
			</div>
		{/if}
	</div>

	<footer class="panel__foot">
		<button
			type="button"
			class="panel__remove"
			disabled={target.kind === 'line' && target.locked}
			onclick={() => onremove(pickOf())}
		>
			Remove
		</button>
		{#if target.kind === 'line' && target.locked}
			<p class="panel__note">Holds units. Take or reject them first.</p>
		{/if}
	</footer>
</aside>

<style lang="scss">
	.panel__rename {
		@include input-base;
		width: 100%;
		font-weight: $font-semibold;
	}

	.panel {
		display: flex;
		flex-direction: column;
		position: relative;
		flex: 0 0 19rem;
		width: 19rem;
		min-height: 0;
		background: $neutral-0;
		border-left: 1px solid $neutral-200;

		&--dragging {
			user-select: none;
		}

		&__grip {
			position: absolute;
			top: 0;
			bottom: 0;
			left: -3px;
			z-index: 2;
			width: 7px;
			cursor: col-resize;
			touch-action: none;

			&::after {
				content: '';
				position: absolute;
				top: 0;
				bottom: 0;
				left: 3px;
				width: 2px;
				background: transparent;
				transition: background $transition-fast;
			}

			&:hover::after { background: $primary-300; }

			&:focus-visible { outline: none; }

			&:focus-visible::after,
			.panel--dragging &::after { background: $solid-primary-600; }
		}

		&__head {
			display: flex;
			align-items: center;
			gap: $space-2;
			padding: $space-2 $space-3;
			border-bottom: 1px solid $neutral-200;
		}

		&__icon {
			flex: 0 0 auto;
			width: 1.125rem;
			height: 1.125rem;
			color: $neutral-500;
		}

		&__titles {
			display: flex;
			flex-direction: row-reverse;
			align-items: baseline;
			justify-content: flex-end;
			gap: $space-2;
			flex: 1 1 auto;
			min-width: 0;
		}

		&__kind {
			flex: 0 0 auto;
			font-family: $font-mono;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__title {
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
			@include truncate;
		}

		&__close {
			display: inline-flex;
			align-items: center;
			justify-content: center;
			flex: 0 0 auto;
			width: 1.75rem;
			height: 1.75rem;
			padding: 0;
			color: $neutral-600;
			background: transparent;
			border: none;
			border-radius: $radius-md;
			cursor: pointer;

			svg { width: 1rem; height: 1rem; }

			&:hover { background: $neutral-100; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 1px;
			}
		}

		&__body {
			display: flex;
			flex-direction: column;
			flex: 1 1 auto;
			gap: $space-4;
			min-height: 0;
			padding: $space-4;
			overflow-y: auto;
			@include scrollbar-thin;
		}

		&__field {
			display: flex;
			flex-direction: column;
			gap: $space-1;

			label,
			.panel__label {
				font-size: $text-sm;
				font-weight: $font-medium;
				color: $neutral-700;
			}

			textarea { @include input-base; }
		}

		&__flow {
			font-family: $font-mono;
			font-size: $text-xs;
			color: $success-700;

			&--idle { color: $neutral-500; }
		}

		&__code {
			resize: vertical;
			min-height: 6rem;

			&--mono {
				font-family: $font-mono;
				font-size: $text-xs;
				white-space: pre;
				overflow: auto;
			}
		}

		&__problem {
			font-size: $text-xs;
			color: $error-700;
		}

		&__note {
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__foot {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			padding: $space-3 $space-4;
			border-top: 1px solid $neutral-200;
		}

		&__remove {
			@include btn;
			align-self: flex-start;
			color: $error-700;
			background: transparent;

			&:hover:not(:disabled) { background: $error-50; }
		}
	}
</style>
