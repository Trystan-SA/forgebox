<script lang="ts">
	import type { Unit, UnitRun } from '#lib/api/types';
	import { listRuns } from '#lib/api/client';
	import LoadError from '#lib/components/LoadError.svelte';
	import Spinner from '#lib/components/Spinner.svelte';
	import { failureMessage } from '#lib/work/errors';
	import {
		contextLabel,
		contextShare,
		costLabel,
		durationLabel,
		journalMoved,
		runStatusLabel,
		runTokens,
		shouldPoll,
		tokensLabel
	} from '#lib/work/run';

	interface Props {
		unit: Unit;
		onrefresh: () => void;
	}

	let { unit, onrefresh }: Props = $props();

	const EVERY = 2000;

	let runs = $state<UnitRun[] | null>(null);
	let error = $state('');
	let now = $state(Date.now());

	const latest = $derived(runs?.at(-1) ?? null);
	const earlier = $derived(runs ? runs.slice(0, -1).reverse() : []);
	const share = $derived(latest ? contextShare(latest) : null);
	const unitId = $derived(unit.id);

	async function load(wanted: string) {
		try {
			const next = await listRuns(wanted);
			if (wanted !== unit.id) return;
			const moved = runs !== null && journalMoved(runs, next);
			runs = next;
			error = '';
			if (moved) onrefresh();
		} catch (err) {
			if (wanted === unit.id) error = failureMessage('Run not loaded', err);
		}
	}

	$effect(() => {
		const wanted = unitId;
		runs = null;
		error = '';
		void load(wanted);
		let busy = false;
		const timer = setInterval(async () => {
			now = Date.now();
			if (busy || (runs && !shouldPoll(unit.state, runs))) return;
			busy = true;
			await load(wanted);
			busy = false;
		}, EVERY);
		return () => clearInterval(timer);
	});

	$effect(() => {
		unit.updated_at;
		void load(unit.id);
	});
</script>

<section class="run" aria-label="Run">
	{#if error}
		<LoadError message={error} onaction={() => load(unit.id)} />
	{/if}
	{#if runs === null}
		{#if !error}<p class="run__note">Loading</p>{/if}
	{:else if !latest}
		<p class="run__note">No run yet. Only AI agent lines on Claude Code run.</p>
	{:else}
		<div class="run__head">
			<span class="run__status run__status--{latest.status}">
				{#if latest.status === 'running'}<Spinner />{/if}
				{runStatusLabel(latest.status)}
			</span>
			<span class="run__line">{latest.line_name}</span>
			{#if latest.model}<span class="run__model">{latest.model}</span>{/if}
		</div>
		{#if latest.status === 'running'}
			<p class="run__activity" title={latest.activity}>{latest.activity || 'Starting'}</p>
		{/if}
		{#if latest.error}
			<p class="run__error" role="alert">{latest.error}</p>
		{/if}
		<dl class="run__meter">
			<div><dt>Cost</dt><dd>{costLabel(latest)}</dd></div>
			<div><dt>Duration</dt><dd>{durationLabel(latest, now)}</dd></div>
			<div><dt>Turns</dt><dd>{latest.turns}</dd></div>
			<div><dt>Tool calls</dt><dd>{latest.tool_calls}</dd></div>
			<div>
				<dt>Tokens</dt>
				<dd title="{latest.input_tokens} input, {latest.output_tokens} output, {latest.cache_read_tokens} cache read, {latest.cache_write_tokens} cache write">
					{tokensLabel(runTokens(latest))}
				</dd>
			</div>
			<div class="run__context">
				<dt>Context</dt>
				<dd>{contextLabel(latest)}</dd>
				{#if share !== null}
					<meter min="0" max="100" high="80" value={share} aria-label="Context used"></meter>
				{/if}
			</div>
		</dl>
		{#if earlier.length > 0}
			<details class="run__earlier">
				<summary>Earlier runs ({earlier.length})</summary>
				<ul>
					{#each earlier as run (run.id)}
						<li>
							<span>{run.line_name}</span>
							<span>{runStatusLabel(run.status)}</span>
							<span>{costLabel(run)}</span>
							<span>{durationLabel(run, now)}</span>
						</li>
					{/each}
				</ul>
			</details>
		{/if}
	{/if}
</section>

<style lang="scss">
	.run {
		display: flex;
		flex-direction: column;
		gap: $space-2;
		min-width: 0;
		font-size: $text-sm;
		color: $neutral-700;

		&__note { color: $neutral-500; }

		&__head {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: $space-2;
		}

		&__status {
			@include badge;
			display: inline-flex;
			align-items: center;
			gap: $space-1;
			color: $neutral-700;
			background: $neutral-100;

			&--running { color: $primary-700; background: $primary-50; }
			&--succeeded { color: $success-700; background: $success-50; }
			&--failed { color: $error-700; background: $error-50; }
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

		&__activity {
			@include truncate;
			font-family: $font-mono;
			font-size: $text-xs;
		}

		&__error {
			padding: $space-2 $space-3;
			color: $error-700;
			background: $error-50;
			border: 1px solid $error-100;
			border-radius: $radius-lg;
			white-space: pre-wrap;
			overflow-wrap: anywhere;
		}

		&__meter {
			display: grid;
			grid-template-columns: repeat(auto-fill, minmax(6.5rem, 1fr));
			gap: $space-2 $space-4;
			margin: 0;

			dt { font-size: $text-xs; color: $neutral-500; }
			dd { margin: 0; font-weight: $font-medium; color: $neutral-900; }
		}

		&__context {
			grid-column: span 2;

			meter { width: 100%; height: 0.5rem; }
		}

		&__earlier {
			font-size: $text-xs;

			summary {
				cursor: pointer;

				&:focus-visible { outline: 2px solid $primary-500; }
			}

			ul { margin: $space-1 0 0; padding: 0; list-style: none; }
			li { display: flex; flex-wrap: wrap; gap: $space-3; padding: $space-1 0; }
		}
	}
</style>
