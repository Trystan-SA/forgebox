<script lang="ts">
	import CostFigure from '#lib/components/work/CostFigure.svelte';
	import { tick } from 'svelte';
	import type { Factory, Unit, UnitRun } from '#lib/api/types';
	import { listRuns, pauseRun } from '#lib/api/client';
	import LoadError from '#lib/components/LoadError.svelte';
	import Spinner from '#lib/components/Spinner.svelte';
	import UnitJournal from '#lib/components/work/UnitJournal.svelte';
	import { failureMessage } from '#lib/work/errors';
	import { downloadExport } from '#lib/work/download';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { canRelaunch, canReject, canTake } from '#lib/work/units';
	import {
		runsPerStep,
		contextLabel,
		contextShare,
		costLabel,
		durationLabel,
		headline,
		journalMoved,
		runError,
		runStatusLabel,
		runTokens,
		shouldPoll,
		tokensLabel
	} from '#lib/work/run';

	interface Props {
		unit: Unit;
		line: string;
		factories: Factory[];
		busy: boolean;
		onrelaunch: (unit: Unit) => void;
		oncancel: (unit: Unit) => void;
		ontake: (unit: Unit) => void;
		onreject: (unit: Unit, reason: string) => Promise<boolean>;
		onclose: () => void;
	}

	let { unit, line, factories, busy, oncancel, onrelaunch, ontake, onreject, onclose }: Props = $props();

	const EVERY = 2000;
	const TICK = 1000;

	let runs = $state<UnitRun[] | null>(null);
	let error = $state('');
	let now = $state(Date.now());
	let refreshed = $state(0);
	let rejecting = $state(false);
	let reason = $state('');
	let field = $state<HTMLInputElement>();
	let opener = $state<HTMLButtonElement>();

	const latest = $derived(runs?.at(-1) ?? null);
	const earlier = $derived(runs ? runs.slice(0, -1).reverse() : []);
	const share = $derived(latest ? contextShare(latest) : null);
	const cost = $derived(latest ? costLabel(latest) : null);
	const failure = $derived(latest ? runError(latest, unit.reason) : '');
	const status = $derived(headline(unit, latest));
	const unitId = $derived(unit.id);
	const going = $derived(unit.state === 'in_progress' && latest?.status === 'running');
	const steps = $derived(runsPerStep(runs ?? []));
	let pausing = $state(false);

	async function setPaused(paused: boolean) {
		pausing = true;
		try {
			await pauseRun(unit.id, paused);
			await load(unit.id);
		} catch (err) {
			pushToast(failureMessage(paused ? 'Not paused' : 'Not resumed', err), 'error', 5000);
		} finally {
			pausing = false;
		}
	}

	let exporting = $state(false);

	async function exportUnit() {
		exporting = true;
		const wanted = unit;
		try {
			await downloadExport(wanted, factories);
		} catch (err) {
			pushToast(failureMessage('Not exported', err), 'error', 5000);
		} finally {
			exporting = false;
		}
	}

	async function load(wanted: string) {
		try {
			const next = await listRuns(wanted);
			if (wanted !== unit.id) return;
			const moved = runs !== null && journalMoved(runs, next);
			runs = next;
			error = '';
			if (moved) refreshed += 1;
		} catch (err) {
			if (wanted === unit.id) error = failureMessage('Run not loaded', err);
		}
	}

	$effect(() => {
		const wanted = unitId;
		let loading = false;
		const clock = setInterval(() => (now = Date.now()), TICK);
		const timer = setInterval(async () => {
			if (loading || (runs && !shouldPoll(unit.state, runs))) return;
			loading = true;
			await load(wanted);
			loading = false;
		}, EVERY);
		return () => {
			clearInterval(clock);
			clearInterval(timer);
		};
	});

	$effect(() => {
		unit.updated_at;
		void load(unit.id);
	});

	async function open() {
		rejecting = true;
		await tick();
		field?.focus();
	}

	async function cancel() {
		rejecting = false;
		reason = '';
		await tick();
		opener?.focus();
	}

	async function reject(event: SubmitEvent) {
		event.preventDefault();
		if (await onreject(unit, reason.trim())) {
			rejecting = false;
			reason = '';
		}
	}
</script>

<section class="unit" aria-label="Selected unit of work">
	<header class="unit__head">
		<div class="unit__top">
			<h2 class="unit__title">{unit.title}</h2>
			<div class="unit__actions">
				{#if going && latest}
					<button type="button" class="btn-secondary" disabled={pausing} onclick={() => setPaused(!latest.paused)}>
						{latest.paused ? 'Resume' : 'Pause'}
					</button>
					<button type="button" class="btn-secondary unit__reject-open" disabled={busy} onclick={() => oncancel(unit)}>
						Cancel run
					</button>
				{/if}
				{#if canRelaunch(unit)}
					<button type="button" class="btn-primary" disabled={busy} onclick={() => onrelaunch(unit)}>Relaunch</button>
				{/if}
				{#if canTake(unit)}
					<button type="button" class={canRelaunch(unit) ? 'btn-secondary' : 'btn-primary'} disabled={busy} onclick={() => ontake(unit)}>
						Take to workbench
					</button>
				{/if}
				{#if canReject(unit)}
					<button type="button" class="btn-secondary unit__reject-open" bind:this={opener} aria-expanded={rejecting} onclick={() => (rejecting ? cancel() : open())}>
						Reject
					</button>
				{/if}
				<button type="button" class="btn-secondary" disabled={exporting} onclick={exportUnit}>Export</button>
				<button type="button" class="unit__close" aria-label="Close unit" onclick={onclose}>
					<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
						<path d="M6 6l12 12M18 6L6 18" />
					</svg>
				</button>
			</div>
		</div>
		<p class="unit__status">
			{#if status.label}
				<span class="unit__state unit__state--{status.tone}">
					{#if status.tone === 'running'}<Spinner size="sm" />{/if}
					{status.label}
				</span>
			{/if}
			<span class="unit__line">{line}</span>
			{#if status.model}<span class="unit__model">{status.model}</span>{/if}
		</p>
		{#if unit.reason}
			<p class="unit__reason unit__reason--{status.tone}">{unit.reason}</p>
		{/if}
	</header>

	{#if rejecting && canReject(unit)}
		<form class="unit__reject" onsubmit={reject}>
			<label for="reject-reason">Reason</label>
			<input
				id="reject-reason"
				bind:this={field}
				bind:value={reason}
				onkeydown={(event) => event.key === 'Escape' && cancel()}
			/>
			<button type="submit" class="btn-danger" disabled={busy || !reason.trim()}>Reject unit</button>
			<button type="button" class="btn-ghost" onclick={cancel}>Cancel</button>
		</form>
	{/if}

	<div class="unit__run">
		{#if error}
			<LoadError message={error} onaction={() => load(unit.id)} />
		{/if}
		{#if runs === null}
			{#if !error}<p class="unit__note">Loading</p>{/if}
		{:else if !latest}
			<p class="unit__note">No run yet. Only AI agent lines on Claude Code run.</p>
		{:else}
			{#if failure}
				<p class="unit__reason unit__reason--error" role="alert">{failure}</p>
			{/if}
			<dl class="unit__meter">
				<div><dt>Duration</dt><dd>{durationLabel(latest, now)}</dd></div>
				<div><dt>Turns</dt><dd>{latest.turns}</dd></div>
				<div><dt>Tool calls</dt><dd>{latest.tool_calls}</dd></div>
				<div>
					<dt>Tokens</dt>
					<dd title="{latest.input_tokens} input, {latest.output_tokens} output, {latest.cache_read_tokens} cache read, {latest.cache_write_tokens} cache write">
						{tokensLabel(runTokens(latest))}
					</dd>
				</div>
				{#if cost}
					<div><dt>Cost</dt><dd><CostFigure run={latest} /></dd></div>
				{/if}
				{#if earlier.length > 0}
					<div>
						<dt>Runs per step</dt>
						<dd>{steps.map((step) => `${step.name} ×${step.count}`).join(' · ')}</dd>
					</div>
				{/if}
				<div class="unit__context">
					<dt>Context</dt>
					<dd>{contextLabel(latest)}</dd>
					{#if share !== null}
						<meter min="0" max="100" high="80" value={share} aria-label="Context used"></meter>
					{/if}
				</div>
			</dl>
		{/if}
	</div>

	<div class="unit__journal">
		<UnitJournal
			unitId={unit.id}
			version={`${unit.updated_at}:${refreshed}`}
			{factories}
			{now}
			live={going && !latest?.paused}
			since={earlier.length > 0 ? (latest?.started_at ?? null) : null}
			previousRuns={earlier.length}
		>
			{#snippet previous()}
				<ul class="unit__earlier">
					{#each earlier as run (run.id)}
						<li>
							<span class="unit__line">{run.line_name}</span>
							<span>{runStatusLabel(run.status)}</span>
							<span>{costLabel(run)}</span>
							<span>{durationLabel(run, now)}</span>
						</li>
					{/each}
				</ul>
			{/snippet}
		</UnitJournal>
	</div>

	{#if going && !latest?.paused && latest}
		<p class="unit__activity" role="status" title={latest.activity}>{latest.activity || 'Starting'}</p>
	{/if}
</section>

<style lang="scss">
	.unit {
		@include card;
		position: absolute;
		z-index: 6;
		top: 4rem;
		bottom: $space-4;
		left: $space-4;
		display: flex;
		flex-direction: column;
		width: min(40rem, calc(100% - #{$space-8}));
		overflow-y: auto;
		font-size: $text-sm;
		color: $neutral-700;

		&__head,
		&__run,
		&__journal { padding: $space-3 $space-4; }

		&__head {
			display: flex;
			flex-direction: column;
			gap: $space-2;
		}

		&__top {
			display: flex;
			flex-wrap: wrap;
			align-items: flex-start;
			justify-content: space-between;
			gap: $space-2;
		}

		&__title {
			flex: 1 1 14rem;
			min-width: 0;
			font-size: $text-lg;
			font-weight: $font-semibold;
			color: $neutral-900;
			overflow-wrap: anywhere;
		}

		&__actions {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: $space-2;
		}

		&__reject-open { color: $error-700; }

		&__close {
			display: inline-flex;
			width: 2rem;
			height: 2rem;
			align-items: center;
			justify-content: center;
			padding: 0;
			color: $neutral-600;
			background: transparent;
			border: none;
			border-radius: $radius-md;
			cursor: pointer;

			svg { width: 1rem; height: 1rem; }

			&:hover { background: $neutral-100; }
			&:focus-visible { outline: 2px solid $primary-500; }
		}

		&__status {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: $space-2;
		}

		&__state {
			@include badge;
			display: inline-flex;
			align-items: center;
			gap: $space-1;
			color: $neutral-700;
			background: $neutral-100;

			&--running { color: $primary-700; background: $primary-50; }
			&--success { color: $success-700; background: $success-50; }
			&--warning { color: $warning-700; background: $warning-50; }
			&--error { color: $error-700; background: $error-50; }
		}

		&__line {
			font-weight: $font-semibold;
			color: $neutral-900;
		}

		&__model {
			font-family: $font-mono;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__reason {
			flex: none;
			max-height: 8rem;
			padding: $space-2 $space-3;
			overflow-y: auto;
			white-space: pre-wrap;
			overflow-wrap: anywhere;
			background: $neutral-50;
			border: 1px solid $neutral-200;
			border-radius: $radius-lg;

			&--warning { color: $warning-700; background: $warning-50; border-color: $warning-100; }
			&--error { color: $error-700; background: $error-50; border-color: $error-100; }
		}

		&__reject {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: $space-2;
			padding: $space-3 $space-4;
			border-top: 1px solid $neutral-200;

			label {
				width: 100%;
				font-weight: $font-medium;
			}

			input {
				@include input-base;
				flex: 1 1 12rem;
				width: auto;
			}
		}

		&__run {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			background: $neutral-50;
			border-top: 1px solid $neutral-200;
			border-bottom: 1px solid $neutral-200;
		}



		&__note { color: $neutral-500; }

		&__meter {
			display: flex;
			flex-wrap: wrap;
			gap: $space-2 $space-6;
			margin: 0;

			dt { font-size: $text-xs; color: $neutral-500; }
			dd { margin: 0; font-weight: $font-medium; color: $neutral-900; }
		}

		&__context {
			flex: 1 1 8rem;

			meter { display: block; width: 100%; height: 0.375rem; }
		}

		&__journal {
			display: flex;
			flex: 1 0 auto;
			flex-basis: 0;
			flex-direction: column;
			gap: $space-2;
			min-height: 16rem;
		}

		&__earlier {
			max-height: 8rem;
			margin: 0;
			padding: $space-1 $space-3;
			overflow-y: auto;
			font-size: $text-xs;
			list-style: none;
			border: 1px solid $neutral-200;
			border-radius: $radius-lg;

			li { display: flex; flex-wrap: wrap; gap: $space-3; padding: $space-1 0; }
		}

		&__activity {
			flex: none;
			padding: $space-2 $space-4;
			font-family: $font-mono;
			font-size: $text-xs;
			color: $primary-700;
			border-top: 1px solid $neutral-200;
			@include truncate;
		}
	}
</style>
