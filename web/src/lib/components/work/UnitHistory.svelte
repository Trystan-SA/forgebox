<script lang="ts">
	import type { Factory, Unit, UnitRun } from '#lib/api/types';
	import { listRuns, pauseRun } from '#lib/api/client';
	import ContextBar from '#lib/components/work/ContextBar.svelte';
	import CostFigure from '#lib/components/work/CostFigure.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import Spinner from '#lib/components/Spinner.svelte';
	import StepTrail from '#lib/components/work/StepTrail.svelte';
	import UnitDoctor from '#lib/components/work/UnitDoctor.svelte';
	import UnitPreview from '#lib/components/work/UnitPreview.svelte';
	import UnitRecords from '#lib/components/work/UnitRecords.svelte';
	import { canPreview } from '#lib/work/session';
	import { tick } from 'svelte';
	import { doctorRefusal } from '#lib/work/doctor';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { downloadExport } from '#lib/work/download';
	import { failureMessage } from '#lib/work/errors';
	import { numberedRuns, openedPull, replayLabel, replayable, runRecords, sendable, type SendTarget } from '#lib/work/history';
	import { formatAt } from '#lib/work/journal';
	import {
		limitUsage,
		tokenDetail,
		durationLabel,
		headline,
		journalMoved,
		runError,
		runStatusLabel,
		runTokens,
		shouldPoll,
		tokensLabel
	} from '#lib/work/run';
	import { stepsOf } from '#lib/work/steps';
	import { canContinue, canRelaunch, canReject, canTake, lineName } from '#lib/work/units';

	interface Props {
		unit: Unit;
		factories: Factory[];
		targets: SendTarget[];
		target: SendTarget | undefined;
		busy: boolean;
		onpick: (key: string) => void;
		onsend: (unit: Unit) => void;
		onreplay: (unit: Unit, runId: string) => void;
		onrelaunch: (unit: Unit) => void;
		oncontinue: (unit: Unit) => void;
		oncancel: (unit: Unit) => void;
		ontake: (unit: Unit) => void;
		onreject: (unit: Unit, reason: string) => Promise<boolean>;
	}

	let { unit, factories, targets, target, busy, onpick, onsend, onreplay, onrelaunch, oncontinue, oncancel, ontake, onreject }: Props = $props();

	const MARKS = { running: '…', succeeded: '✓', failed: '!', stopped: '■' };

	let runs = $state<UnitRun[] | null>(null);
	let error = $state('');
	let now = $state(Date.now());
	let refreshed = $state(0);
	let chosen = $state('');
	let pausing = $state(false);
	let doctoring = $state(false);
	let exporting = $state(false);
	let rejecting = $state(false);
	let reason = $state('');
	let field = $state<HTMLInputElement>();
	let opener = $state<HTMLButtonElement>();

	const latest = $derived(runs?.at(-1) ?? null);
	const shown = $derived(runs?.find((run) => run.id === chosen) ?? latest);
	const listed = $derived(numberedRuns(runs ?? []));
	const number = $derived(listed.find((item) => item.run.id === shown?.id)?.n ?? 0);
	const onLatest = $derived(shown?.id === latest?.id);
	const going = $derived(unit.state === 'in_progress' && latest?.status === 'running');
	const status = $derived(headline(unit, latest));
	const failure = $derived(shown ? runError(shown, unit.reason) : '');
	const canReplay = $derived(replayable(unit, listed.length));
	const pull = $derived(openedPull(unit.reason));
	const canSend = $derived(sendable(unit, listed.length, targets));
	const unitId = $derived(unit.id);
	const refusal = $derived(doctorRefusal(runs ?? []));
	const steps = $derived(stepsOf(unit, runs ?? [], factories));
	const trailed = $derived(runs !== null && steps.length > 1);
	const factory = $derived(factories.find((f) => f.id === unit.factory_id));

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
		const clock = setInterval(() => (now = Date.now()), 1000);
		const timer = setInterval(async () => {
			if (loading || (runs && !shouldPoll(unit.state, runs))) return;
			loading = true;
			await load(wanted);
			loading = false;
		}, 2000);
		return () => {
			clearInterval(clock);
			clearInterval(timer);
		};
	});

	$effect(() => {
		unit.updated_at;
		void load(unit.id);
	});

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

	async function exportUnit() {
		exporting = true;
		try {
			await downloadExport(unit, factories);
		} catch (err) {
			pushToast(failureMessage('Not exported', err), 'error', 5000);
		} finally {
			exporting = false;
		}
	}

	async function openReject() {
		rejecting = true;
		await tick();
		field?.focus();
	}

	async function closeReject() {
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

{#snippet exportButton()}
	<button type="button" class="history__icon" aria-label="Export" title="Export" disabled={exporting} onclick={exportUnit}>
		<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
			<path d="M12 3v12M7 10l5 5 5-5M4 21h16" />
		</svg>
	</button>
{/snippet}

<article class="history">
	<header class="history__head">
		<div class="history__intro">
			<a class="history__link" href="/work">← All work</a>
			<h1 class="history__title">{unit.title}</h1>
			<p class="history__meta">
				{#if status.label}
					<span class="history__state history__state--{status.tone}">{status.label}</span>
				{/if}
				{#if unit.place === 'workbench'}
					<span>On your <a class="history__link" href="/workbench?unit={unit.id}">Workbench</a></span>
				{:else}
					<span>
						<a class="history__link" href="/factory?factory={unit.factory_id}">{factory?.name ?? 'Factory'}</a>
						{#if !trailed}/ {lineName(factories, unit.factory_id, unit.line_id)}{/if}
					</span>
				{/if}
				{#if status.model}<span class="history__model">{status.model}</span>{/if}
				{#if runs}<span>{runs.length === 1 ? '1 run' : `${runs.length} runs`}</span>{/if}
			</p>
		</div>
		<div class="history__actions">
			<button type="button" title={refusal || (doctoring ? 'Back to the runs' : 'Get advice on speed, cost, interventions and quality')} class="btn-secondary history__doctor" aria-pressed={doctoring} disabled={!!refusal} onclick={() => (doctoring = !doctoring)}>Doctor</button>
			{#if going && latest}
				<button type="button" title={latest.paused ? 'Resume the run' : 'Pause the run'} class="btn-secondary" disabled={pausing} onclick={() => setPaused(!latest.paused)}>
					{latest.paused ? 'Resume' : 'Pause'}
				</button>
				<button type="button" title="Stop the run and stall the request" class="btn-secondary history__danger" disabled={busy} onclick={() => oncancel(unit)}>Cancel run</button>
			{/if}
			{#if canReject(unit)}
				<button type="button" title="Refuse this request, with a reason" class="btn-secondary history__danger" bind:this={opener} aria-expanded={rejecting} onclick={() => (rejecting ? closeReject() : openReject())}>Reject</button>
			{/if}
			{#if canTake(unit)}
				<button type="button" title="Move the request to your workbench" class={canRelaunch(unit) || canContinue(unit, latest, factories) ? 'btn-secondary' : 'btn-primary'} disabled={busy} onclick={() => ontake(unit)}>Take to workbench</button>
			{/if}
			{#if canContinue(unit, latest, factories)}
				<button type="button" title="Run what comes next with what this line left" class="btn-primary" disabled={busy} onclick={() => oncontinue(unit)}>Continue</button>
			{/if}
			{#if canRelaunch(unit)}
				<button type="button" title="Run the current line again" class="btn-primary" disabled={busy} onclick={() => onrelaunch(unit)}>Relaunch</button>
			{/if}
		</div>
	</header>

	{#if rejecting && canReject(unit)}
		<form class="history__form" onsubmit={reject}>
			<input class="history__input" aria-label="Reason" placeholder="Reason" bind:this={field} bind:value={reason} onkeydown={(event) => event.key === 'Escape' && closeReject()} />
			<button type="submit" title={reason.trim() ? 'Reject the request' : 'Give a reason first'} class="btn-danger" disabled={busy || !reason.trim()}>Reject unit</button>
			<button type="button" title="Close without rejecting" class="btn-ghost" onclick={closeReject}>Cancel</button>
		</form>
	{/if}

	{#if canSend}
		{#if target}
			<form class="history__form" onsubmit={(event) => { event.preventDefault(); onsend(unit); }}>
				<select class="history__input" aria-label="Line" value={target.key} onchange={(event) => onpick(event.currentTarget.value)}>
					{#each targets as option (option.key)}
						<option value={option.key}>{option.label}</option>
					{/each}
				</select>
				<button type="submit" title="Run the request on this line" class={listed.length === 0 ? 'btn-primary' : 'btn-secondary'} disabled={busy}>Send to factory</button>
				<span class="history__hint">Stops the worker. The line starts from a fresh clone.</span>
			</form>
		{:else}
			<p class="history__hint">To send this back, add a Claude Code agent line to a factory.</p>
		{/if}
	{/if}

	{#if trailed}
		<StepTrail {steps} shown={shown?.exit_id || shown?.line_id || ''} onshow={(runId) => (chosen = runId === latest?.id ? '' : runId)} />
	{/if}

	{#if pull}
		<p class="history__opened">Pull request opened: <a href={pull} target="_blank" rel="noopener noreferrer">{pull}</a></p>
	{:else if unit.reason}
		<p class="history__alert">{unit.reason}</p>
	{/if}
	{#if error}
		<LoadError message={error} onaction={() => load(unit.id)} />
	{/if}

	{#if canPreview(unit, runs ?? [])}
		{#key unit.id}
			<UnitPreview unitId={unit.id} />
		{/key}
	{/if}

	{#if doctoring}
		{#key unit.id}
			<UnitDoctor unitId={unit.id} {refusal} onclose={() => (doctoring = false)} />
		{/key}
	{:else}
		<div class="history__body">
			{#if listed.length > 1}
				<nav class="history__runs" aria-label="Runs">
					<ul>
						{#each listed as { run, n } (run.id)}
							<li>
								<button type="button" title="Show run {n}" class="run" aria-pressed={run.id === shown?.id} onclick={() => (chosen = run.id === latest?.id ? '' : run.id)}>
									<span class="run__mark run__mark--{run.status}" aria-hidden="true">{MARKS[run.status]}</span>
									<span class="run__text">
										<span class="run__name">Run {n} · {runStatusLabel(run.status)}</span>
										<span class="run__detail">{formatAt(run.started_at).slice(5, 16)} · {run.turns} turns</span>
									</span>
								</button>
							</li>
						{/each}
					</ul>
				</nav>
			{/if}

			<section class="history__run" aria-label={number ? `Run ${number}` : 'Steps'}>
				{#if shown}
					<div class="history__bar">
						<dl class="history__stats">
							<div><dt>Duration</dt><dd>{durationLabel(shown, now)}</dd></div>
							<div><dt>Turns</dt><dd>{shown.turns}</dd></div>
							<div><dt>Tool calls</dt><dd>{shown.tool_calls}</dd></div>
							{#if shown.context_tokens}
								<div>
									<dt>Context</dt>
									<dd><ContextBar run={shown} /></dd>
								</div>
							{/if}
						</dl>
						<div class="history__actions">
							{#if canReplay}
								<button type="button" class="history__icon" aria-label={replayLabel(shown, unit.place)} title={replayLabel(shown, unit.place)} disabled={busy} onclick={() => onreplay(unit, shown.id)}>
									<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
										<path d="M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5" />
									</svg>
								</button>
							{/if}
							{@render exportButton()}
						</div>
					</div>
					<dl class="history__stats history__stats--spend">
						<div>
							<dt>Tokens</dt>
							<dd>{tokensLabel(runTokens(shown))}</dd>
							<dd class="history__detail">{tokenDetail(shown)}</dd>
						</div>
						{#each limitUsage(shown) as limit (limit.label)}
							<div>
								<dt>{limit.label}</dt>
								<dd>{limit.spent}</dd>
								<dd class="history__detail">{limit.used}</dd>
							</div>
						{/each}
						<div>
							<dt>API price</dt>
							<dd><CostFigure run={shown} /></dd>
							{#if limitUsage(shown).length}<dd class="history__detail">Not billed</dd>{/if}
						</div>
					</dl>
					{#if failure}
						<p class="history__error" role="alert">{failure}</p>
					{/if}
				{/if}
				{#if !shown}
					<div class="history__bar history__bar--bare">{@render exportButton()}</div>
				{/if}
				<div class="history__steps">
					{#if runs === null}
						{#if !error}<p class="history__hint">Loading</p>{/if}
					{:else}
						<UnitRecords
							unitId={unit.id}
							version={`${unit.updated_at}:${refreshed}`}
							{factories}
							{now}
							live={going && !latest?.paused && onLatest}
							going={going && onLatest}
							only={shown ? (records) => runRecords(records, runs ?? [], shown.id) : undefined}
						/>
					{/if}
				</div>
				{#if going && latest && !latest.paused && onLatest}
					<p class="history__activity" role="status">
						<Spinner size="sm" />
						<span>{latest.activity || 'Starting'}</span>
					</p>
				{/if}
			</section>
		</div>
	{/if}
</article>

<style lang="scss">
	.history {
		display: flex;
		flex-direction: column;
		gap: $space-3;
		font-size: $text-sm;
		color: $neutral-700;

		@include lg {
			flex: 1;
			min-height: 0;
		}

		&__head {
			display: flex;
			flex-wrap: wrap;
			align-items: flex-end;
			justify-content: space-between;
			gap: $space-4;
		}

		&__intro {
			display: flex;
			flex-direction: column;
			gap: $space-1;
			min-width: 0;
		}

		&__link {
			font-weight: $font-medium;
			color: $primary-700;

			&:focus-visible { outline: 2px solid $primary-500; outline-offset: 2px; }
		}

		&__title {
			font-size: $text-lg;
			font-weight: $font-bold;
			color: $neutral-900;
			overflow-wrap: anywhere;
		}

		&__meta {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: $space-1 $space-3;
		}

		&__state {
			@include badge;
			background: $neutral-100;

			&--running { color: $primary-700; background: $primary-50; }
			&--success { color: $success-700; background: $success-50; }
			&--warning { color: $warning-700; background: $warning-50; }
			&--error { color: $error-700; background: $error-50; }
		}

		&__actions,
		&__form {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: $space-2;
		}

		&__icon {
			@include flex-center;
			width: 2.25rem;
			height: 2.25rem;
			color: $neutral-700;
			background: $neutral-0;
			border: 1px solid $neutral-300;
			border-radius: $radius-lg;
			cursor: pointer;

			&:hover:not(:disabled) { background: $neutral-50; }
			&:focus-visible { outline: 2px solid $primary-500; outline-offset: 2px; }
			&:disabled { opacity: 0.5; cursor: not-allowed; }
		}

		&__model {
			font-family: $font-mono;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__danger { color: $error-700; }

		&__doctor[aria-pressed='true'] {
			color: $primary-700;
			background: $primary-50;
			border-color: $primary-300;
		}

		&__input {
			@include input-base;
			flex: 0 1 20rem;
			width: auto;
		}

		&__hint {
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__opened {
			padding: $space-3;
			font-size: $text-sm;
			color: $neutral-800;
			overflow-wrap: anywhere;
			background: $success-50;
			border: 1px solid $success-100;
			border-radius: $radius-lg;

			a {
				color: $primary-700;
				text-decoration: underline;

				&:focus-visible { outline: 2px solid $primary-500; outline-offset: 2px; }
			}
		}

		&__alert {
			flex: none;
			max-height: 6rem;
			overflow-y: auto;
			padding: $space-2 $space-3;
			color: $warning-700;
			white-space: pre-wrap;
			overflow-wrap: anywhere;
			background: $warning-50;
			border: 1px solid $warning-100;
			border-radius: $radius-lg;
		}

		&__body {
			display: flex;
			flex-wrap: wrap;
			align-items: flex-start;
			gap: $space-3;

			@include lg {
				flex: 1;
				flex-wrap: nowrap;
				align-items: stretch;
				min-height: 20rem;
			}
		}

		&__runs {
			flex: 1 1 14rem;

			@include lg {
				flex: 0 0 14rem;
				overflow-y: auto;
				@include scrollbar-thin;
			}

			ul {
				display: flex;
				flex-direction: column;
				gap: $space-1;
				margin: 0;
				padding: 0;
				list-style: none;
			}
		}

		&__run {
			@include card;
			flex: 999 1 30rem;
			display: flex;
			flex-direction: column;
			min-width: 0;
			overflow: hidden;
		}

		&__bar {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			justify-content: space-between;
			gap: $space-3;
			padding: $space-3 $space-4;
			border-bottom: 1px solid $neutral-200;
		}

		&__bar--bare { justify-content: flex-end; }

		&__stats {
			display: flex;
			flex-wrap: wrap;
			gap: $space-2 $space-6;
			margin: 0;

			dt { font-size: $text-xs; color: $neutral-500; }
			dd { margin: 0; font-weight: $font-semibold; color: $neutral-900; }

			.history__detail {
				font-size: $text-xs;
				font-weight: $font-normal;
				color: $neutral-500;
			}
		}

		&__stats--spend {
			padding: $space-3 $space-4;
			border-bottom: 1px solid $neutral-200;
		}

		&__error {
			padding: $space-3 $space-4;
			color: $error-700;
			white-space: pre-wrap;
			overflow-wrap: anywhere;
			background: $error-50;
			border-bottom: 1px solid $error-100;
		}

		&__steps {
			display: flex;
			flex-direction: column;
			padding: $space-3 $space-4;

			@include lg {
				flex: 1;
				min-height: 0;
				overflow-y: auto;
				@include scrollbar-thin;
			}
		}

		&__activity {
			display: flex;
			align-items: center;
			gap: $space-2;
			padding: $space-2 $space-4;
			color: $primary-700;
			border-top: 1px solid $neutral-200;
		}
	}

	.run {
		display: flex;
		align-items: flex-start;
		gap: $space-3;
		width: 100%;
		padding: $space-2 $space-3;
		text-align: left;
		background: transparent;
		border: 1px solid transparent;
		border-radius: $radius-lg;
		cursor: pointer;

		&:hover { background: $neutral-100; }
		&:focus-visible { outline: 2px solid $primary-500; outline-offset: 2px; }

		&[aria-pressed='true'] {
			background: $primary-50;
			border-color: $primary-300;
		}

		&__mark {
			@include flex-center;
			flex: none;
			width: 1.25rem;
			height: 1.25rem;
			font-size: $text-xs;
			font-weight: $font-bold;
			color: $white;
			background: $neutral-500;
			border-radius: $radius-full;

			&--failed { background: $solid-error-700; }
			&--succeeded { background: $solid-success-700; }
			&--running { background: $solid-primary-600; }
		}

		&__text { display: flex; flex-direction: column; }
		&__name { font-weight: $font-semibold; color: $neutral-900; }
		&__detail { font-size: $text-xs; color: $neutral-600; }
	}
</style>
