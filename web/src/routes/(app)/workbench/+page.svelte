<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import type { Unit } from '#lib/api/types';
	import { createUnit, listUnits } from '#lib/api/client';
	import ConfirmModal from '#lib/components/ConfirmModal.svelte';
	import SessionPanel from '#lib/components/work/SessionPanel.svelte';
	import UnitRow from '#lib/components/work/UnitRow.svelte';
	import { connectStep, onceEach } from '#lib/work/claude';
	import { unitStatus } from '#lib/work/session';
	import {
		addTerminal,
		forgetSessions,
		loadSession,
		removeWorker,
		sessionStore,
		startSession
	} from '#lib/stores/sessions.svelte';
	import { projectStore } from '#lib/stores/projects.svelte';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { failureMessage } from '#lib/work/errors';
	import { nextWorkerName, unitAfterRemoval } from '#lib/work/units';

	let units = $state<Unit[]>([]);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let busy = $state(false);
	let pendingDelete = $state<Unit | null>(null);

	const wantedTerminal = $derived(page.url.searchParams.get('terminal'));

	const projectId = projectStore.selectedId ?? '';

	const selected = $derived(
		units.find((u) => u.id === page.url.searchParams.get('unit')) ?? units[0] ?? null
	);

	onMount(() => forgetSessions);

	onMount(async () => {
		try {
			units = await listUnits(projectId, 'workbench');
			void Promise.all(units.map((unit) => loadSession(unit.id)));
		} catch (err) {
			error = failureMessage('Workbench not loaded', err);
		} finally {
			loading = false;
		}
	});

	const connecting = $derived(page.url.searchParams.get('connect') === 'claude');
	const tried = onceEach();

	$effect(() => {
		if (!connecting) {
			tried.reset();
			return;
		}
		if (loading || error) return;
		const unit = selected;
		const step = connectStep({
			worker: unit !== null,
			loaded: unit !== null && unit.id in sessionStore.byUnit,
			status: unitStatus(unit ? (sessionStore.byUnit[unit.id] ?? null) : null),
			bench: unit ? (sessionStore.terminals[unit.id] ?? null) : null
		});
		if (step.do === 'wait' || !tried.take(step.do)) return;
		untrack(() => {
			if (step.do === 'create') {
				tried.take('start');
				void open();
			}
			else if (!unit) return;
			else if (step.do === 'start') void startSession(unit.id);
			else if (step.do === 'open') void addTerminal(unit.id, 'claude');
			else if (step.do === 'show') void goto(`/workbench?unit=${unit.id}&terminal=${step.terminal}`, { replace: true });
			else pushToast('Claude is not offered on this workbench', 'error', 5000);
		});
	});

	async function confirmDelete() {
		const unit = pendingDelete;
		if (!unit) return;
		const next = unitAfterRemoval(units, unit.id, selected?.id ?? null);
		if (await removeWorker(unit.id)) {
			units = units.filter((u) => u.id !== unit.id);
			pendingDelete = null;
			await goto(next ? `/workbench?unit=${next}` : '/workbench');
		} else {
			pendingDelete = null;
		}
	}

	async function open() {
		busy = true;
		try {
			const unit = await createUnit({
				project_id: projectId,
				title: nextWorkerName(units)
			});
			units = [unit, ...units];
			await goto(`/workbench?unit=${unit.id}${connecting ? '&connect=claude' : ''}`);
			await loadSession(unit.id);
			await startSession(unit.id);
		} catch (err) {
			pushToast(failureMessage('Worker not created', err), 'error', 5000);
		} finally {
			busy = false;
		}
	}

</script>

<div class="bench">
	<nav class="bench__units" aria-label="Units of work">
		<header class="bench__head">
			<h2 class="bench__caption">Workers</h2>
			<button
				type="button"
				class="bench__add"
				aria-label="New worker"
				title="New worker"
				disabled={busy}
				onclick={open}
			>
				<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
					<path d="M12 5v14M5 12h14" />
				</svg>
			</button>
		</header>

		{#if loading}
			<p class="bench__note">Loading</p>
		{:else if error}
			<p class="bench__error">{error}</p>
		{:else if units.length === 0}
			<div class="bench__none">
				<p class="bench__none-title">No worker yet</p>
				<p class="bench__none-text">A sandbox with its own terminals, running your project.</p>
				<button type="button" class="btn-primary" disabled={busy} onclick={open}>New worker</button>
			</div>
		{:else}
			<ul class="bench__list">
				{#each units as unit (unit.id)}
					<li>
						<UnitRow
							{unit}
							selected={unit.id === selected?.id}
							terminalId={wantedTerminal}
							ondelete={(u) => (pendingDelete = u)}
						/>
					</li>
				{/each}
			</ul>
		{/if}
	</nav>

	{#if selected}
		{#key selected.id}
			<SessionPanel
				unitId={selected.id}
				unitTitle={selected.title}
				projectId={selected.project_id}
				terminalId={wantedTerminal}
			/>
		{/key}
	{/if}
</div>

<ConfirmModal
	open={pendingDelete !== null}
	title="Delete worker"
	message={pendingDelete
		? `Delete ${pendingDelete.title}? Its terminals and sandbox are destroyed. Pushed work stays in Git. This cannot be undone.`
		: ''}
	confirmLabel="Delete"
	variant="danger"
	busy={pendingDelete ? sessionStore.busy[pendingDelete.id] === true : false}
	onConfirm={confirmDelete}
	onCancel={() => (pendingDelete = null)}
/>

<style lang="scss">
	.bench {
		display: flex;
		flex-direction: column;
		height: 100%;
		overflow-y: auto;
		background: $neutral-50;

		@include lg {
			display: grid;
			grid-template-columns: 18rem minmax(0, 1fr);
			overflow: hidden;
		}

		&__units {
			display: flex;
			flex-direction: column;
			gap: $space-4;
			padding: $space-4;
			background: $neutral-0;
			border-bottom: 1px solid $neutral-200;

			@include lg {
				border-bottom: 0;
				border-right: 1px solid $neutral-200;
				overflow-y: auto;
				@include scrollbar-thin;
			}
		}

		&__head {
			display: flex;
			align-items: center;
			justify-content: space-between;
		}

		&__caption {
			margin: 0;
			font-size: $text-xs;
			font-weight: $font-semibold;
			letter-spacing: 0.04em;
			text-transform: uppercase;
			color: $neutral-500;
		}

		&__add {
			@include flex-center;
			width: 2rem;
			height: 2rem;
			padding: 0;
			color: $neutral-600;
			background: transparent;
			border: 0;
			border-radius: $radius-md;
			cursor: pointer;
			transition: background $transition-fast, color $transition-fast;

			svg { width: 1.125rem; height: 1.125rem; }

			&:hover:not(:disabled) {
				color: $primary-700;
				background: $neutral-100;
			}

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&:disabled { opacity: 0.5; cursor: not-allowed; }
		}

		&__list {
			display: flex;
			flex-direction: column;
			gap: $space-1;
			margin: 0;
			padding: 0;
			list-style: none;
		}

		&__none {
			display: flex;
			flex-direction: column;
			align-items: center;
			gap: $space-1;
			padding: $space-6 $space-4;
			text-align: center;
			border: 2px dashed $neutral-200;
			border-radius: $radius-xl;

			.btn-primary { margin-top: $space-3; }
		}

		&__none-title {
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
		}

		&__none-text {
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__note {
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__error {
			font-size: $text-sm;
			color: $error-600;
		}
	}
</style>
