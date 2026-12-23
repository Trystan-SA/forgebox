<script lang="ts">
	import type { Factory, UnitAttachment, UnitRecord } from '#lib/api/types';
	import { attachmentUrl, listAttachments, listJournal } from '#lib/api/client';
	import { sizeLabel } from '#lib/work/form';
	import LoadError from '#lib/components/LoadError.svelte';
	import { failureMessage } from '#lib/work/errors';
	import { atBottom } from '#lib/work/run';
	import {
		elapsed,
		isFolded,
		isRaw,
		kindLabel,
		ofLatestRun,
		preview,
		rows,
		spent,
		thinkingSince,
		waiting
	} from '#lib/work/journal';
	import type { Snippet } from 'svelte';

	interface Props {
		unitId: string;
		version: string;
		factories: Factory[];
		now: number;
		live: boolean;
		since: string | null;
		previousRuns: number;
		previous?: Snippet;
		timeline?: boolean;
		only?: (records: UnitRecord[]) => UnitRecord[];
	}

	let { unitId, version, factories, now, live, since, previousRuns, previous, timeline = false, only }: Props = $props();

	const opened = $derived(unitId);
	let records = $state<UnitRecord[] | null>(null);
	let error = $state('');
	let loaded = '';
	let attachments = $state<UnitAttachment[]>([]);
	let shots = $state<Record<string, string>>({});
	let shotError = $state('');

	let list = $state<HTMLOListElement>();
	let following = true;

	let unfolded = $state('');
	const kept = $derived(only ? only(records ?? []) : (records ?? []));
	const split = $derived(ofLatestRun(kept, since));
	const folded = $derived(unfolded !== since);
	const items = $derived(rows(folded ? split.latest : kept, factories));
	const idle = $derived(live ? thinkingSince(items) : null);

	$effect(() => {
		records;
		if (list && following) list.scrollTop = list.scrollHeight;
	});

	async function load() {
		const wanted = `${unitId}:${version}`;
		if (wanted === loaded) return;
		loaded = wanted;
		try {
			const next = await listJournal(unitId);
			if (loaded !== wanted) return;
			records = next;
			error = '';
			const list = await listAttachments(unitId);
			if (loaded !== wanted) return;
			attachments = list;
			void showShots(wanted, list);
		} catch (err) {
			if (loaded !== wanted) return;
			loaded = '';
			error = failureMessage('Journal not loaded', err);
		}
	}

	async function showShots(wanted: string, list: UnitAttachment[]) {
		for (const a of list) {
			if (shots[a.id]) continue;
			try {
				const url = await attachmentUrl(unitId, a.id);
				if (loaded !== wanted) {
					URL.revokeObjectURL(url);
					return;
				}
				shots = { ...shots, [a.id]: url };
			} catch (err) {
				shotError = failureMessage('Image not loaded', err);
			}
		}
	}

	$effect(() => {
		void load();
	});

	$effect(() => () => {
		for (const url of Object.values(shots)) URL.revokeObjectURL(url);
	});

	$effect(() => {
		opened;
		records = null;
		following = true;
		attachments = [];
		shots = {};
		shotError = '';
	});
</script>

<section class="journal" class:journal--timeline={timeline} aria-label="Journal">
	{#if !timeline}<h3 class="journal__title">Journal</h3>{/if}
	{#if error}
		<LoadError message={error} onaction={() => load()} />
	{:else if records === null}
		<p class="journal__note">Loading</p>
	{:else if records.length === 0}
		<p class="journal__note">Nothing was recorded for this unit.</p>
	{:else}
		<ol
			class="journal__list"
			bind:this={list}
			onscroll={() => (following = list ? atBottom(list) : true)}
		>
			{#if since}
				<li>
					<button
						type="button"
						class="journal__previous"
						aria-expanded={!folded}
						onclick={() => (unfolded = folded ? (since ?? '') : '')}
					>
						{folded ? '▸' : '▾'} Previous runs ({previousRuns})
					</button>
					{#if !folded}{@render previous?.()}{/if}
				</li>
			{/if}
			{#each items as row, index (row.record.id)}
				{#if row.day}
					<li class="journal__day">{row.day}</li>
				{/if}
				<li class="record record--{row.record.kind}">
					<time
						class="record__at"
						datetime={row.record.at}
						title={records ? elapsed(records[0].at, row.record.at) : ''}>{row.time}</time
					>
					<div class="record__body">
						{#if (!row.action && (row.record.kind !== 'output' || row.took || row.tokens)) || row.who}
							<div class="record__head">
								{#if !row.action && row.record.kind !== 'output'}
									<span class="record__kind">{kindLabel(row.record.kind)}</span>
								{/if}
								{#if row.who}<span>{row.who}</span>{/if}
								{#if !row.action}
									{#if row.took}<span>{row.took}</span>{/if}
									{#if row.tokens}<span title={row.tokens.detail}>{row.tokens.label}</span>{/if}
								{/if}
							</div>
						{/if}
						{#if row.action}
							<details class="action" class:action--failed={row.action.failed}>
								<summary>
									<span class="action__tool">{row.action.tool}</span>
									<span class="action__target">{preview(row.action.target)}</span>
									{#if row.action.outcome}<span class="action__outcome">{row.action.outcome}</span>{/if}
									{#if row.action.ended}
										<span class="action__outcome">{spent(row.record.at, row.action.ended)}</span>
									{:else if live && waiting(items, index)}
										<span class="action__running">Running {spent(row.record.at, now)}</span>
									{/if}
									{#if row.tokens}<span class="action__outcome" title={row.tokens.detail}>{row.tokens.label}</span>{/if}
								</summary>
								{#if row.action.target}<pre class="record__text record__text--raw">{row.action.target}</pre>{/if}
								{#if row.action.result}<pre class="record__text record__text--raw action__result">{row.action.result}</pre>{/if}
							</details>
						{:else if row.record.text}
							{#if isFolded(row.record.kind, row.record.text)}
								<details class="record__more">
									<summary>{preview(row.record.text)}</summary>
									<pre class="record__text" class:record__text--raw={isRaw(row.record.kind) && row.record.kind !== 'thought'}>{row.record.text}</pre>
								</details>
							{:else if isRaw(row.record.kind) && row.record.kind !== 'thought'}
								<pre class="record__text record__text--raw">{row.record.text}</pre>
							{:else}
								<p class="record__text">{row.record.text}</p>
							{/if}
						{/if}
					</div>
				</li>
			{/each}
			{#if idle}
				<li class="journal__thinking">Thinking {spent(idle, now)}</li>
			{/if}
		</ol>
		{#if attachments.length > 0}
			<ul class="journal__images" aria-label="Images">
				{#each attachments as a (a.id)}
					<li class="shot">
						{#if shots[a.id]}
							<a href={shots[a.id]} target="_blank" rel="noopener"><img src={shots[a.id]} alt={a.name} /></a>
						{:else}
							<span class="shot__wait" aria-hidden="true"></span>
						{/if}
						<span class="shot__name">{a.name}</span>
						<span class="shot__size">{sizeLabel(a.size)}</span>
					</li>
				{/each}
			</ul>
			{#if shotError}
				<p class="journal__note" role="alert">{shotError}</p>
			{/if}
		{/if}
	{/if}
</section>

<style lang="scss">
	.journal {
		display: flex;
		flex: 1 0 auto;
		flex-direction: column;
		gap: $space-2;
		min-height: 0;

		&__title {
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-700;
		}

		&__previous {
			width: 100%;
			padding: $space-1 $space-2;
			font-size: $text-xs;
			color: $neutral-600;
			text-align: left;
			background: $neutral-50;
			border: 1px dashed $neutral-300;
			border-radius: $radius-md;
			cursor: pointer;

			&:hover { background: $neutral-100; }
			&:focus-visible { outline: 2px solid $primary-500; }
		}

		&__thinking {
			font-size: $text-xs;
			color: $primary-700;
		}

		&__day {
			font-size: $text-xs;
			color: $neutral-500;
			text-align: center;
		}

		&__images {
			display: flex;
			flex-wrap: wrap;
			gap: $space-2;
			margin: 0;
			padding: 0;
			list-style: none;
		}

		&__note {
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__list {
			display: flex;
			flex: 1 1 0;
			flex-direction: column;
			gap: $space-3;
			min-height: 10rem;
			margin: 0;
			padding: 0 $space-1 0 0;
			overflow-y: auto;
			list-style: none;
			@include scrollbar-thin;
		}
	}

	.record {
		display: grid;
		grid-template-columns: 4rem minmax(0, 1fr);
		gap: $space-2;

		&__at {
			font-family: $font-mono;
			font-size: $text-xs;
			line-height: 1.75rem;
			color: $neutral-500;
		}

		&__body {
			display: flex;
			flex-direction: column;
			justify-content: center;
			gap: $space-1;
			min-width: 0;
			min-height: 1.75rem;
		}

		&__head {
			display: flex;
			flex-wrap: wrap;
			gap: $space-1 $space-2;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__kind {
			font-weight: $font-semibold;
			color: $neutral-800;
		}

		&--failed &__kind { color: $error-700; }

		&__more summary {
			@include truncate;
			cursor: pointer;
			font-size: $text-sm;
			color: $neutral-700;

			&:focus-visible { outline: 2px solid $primary-500; }
		}

		&__text {
			margin: 0;
			font-size: $text-sm;
			color: $neutral-800;
			white-space: pre-wrap;
			overflow-wrap: anywhere;
			font-family: inherit;

			&--raw {
				padding: $space-2;
				font-family: $font-mono;
				font-size: $text-xs;
				background: $neutral-50;
				border-radius: $radius-md;
			}
		}

		&--failed &__text { color: $error-700; background: $error-50; }
	}

	.action {
		min-width: 0;
		border: 1px solid $neutral-200;
		border-radius: $radius-lg;

		&--failed { border-color: $error-100; background: $error-50; }

		summary {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: 0 $space-2;
			min-height: 1.75rem;
			padding: 0 $space-2;
			font-size: $text-xs;
			cursor: pointer;
			border-radius: $radius-lg;

			&:hover { background: $neutral-50; }
			&:focus-visible { outline: 2px solid $primary-500; }

			&::before { content: '▸'; color: $neutral-500; }
		}

		&[open] summary::before { content: '▾'; }

		&__tool { font-weight: $font-semibold; color: $neutral-900; }

		&__target {
			flex: 1 1 8rem;
			min-width: 0;
			font-family: $font-mono;
			color: $neutral-700;
			@include truncate;
		}

		&__outcome { flex: none; color: $neutral-500; }
		&__running { flex: none; font-weight: $font-medium; color: $primary-700; }
		&--failed &__outcome { font-weight: $font-medium; color: $error-700; }

		pre { max-height: 16rem; margin: 0 $space-1 $space-1; overflow: auto; }
	}

	.journal--timeline {
		.journal__list {
			flex: none;
			gap: 0;
			min-height: 0;
			padding: 0;
			overflow: visible;
		}

		.journal__day { padding-bottom: $space-3; text-align: left; }

		.record {
			position: relative;
			grid-template-columns: minmax(0, 1fr) auto;
			align-items: start;
			padding: 0 0 $space-4 $space-6;

			&::before {
				content: '';
				position: absolute;
				top: 0.625rem;
				left: 0;
				width: 0.5rem;
				height: 0.5rem;
				background: $neutral-0;
				border: 2px solid $neutral-400;
				border-radius: $radius-full;
			}

			&::after {
				content: '';
				position: absolute;
				top: 1.375rem;
				bottom: 0;
				left: calc(0.25rem - 0.5px);
				width: 1px;
				background: $neutral-200;
			}

			&:last-of-type::after { content: none; }
		}

		.record--action::before { border-color: $primary-500; }
		.record--failed::before { border-color: $solid-error-600; }
		.record__body { grid-column: 1; grid-row: 1; }
		.record__at { grid-column: 2; grid-row: 1; }
	}

	.shot {
		display: flex;
		flex-direction: column;
		gap: 2px;
		width: 6rem;
		font-size: $text-xs;

		a, &__wait {
			display: block;
			width: 100%;
			height: 4.5rem;
			overflow: hidden;
			background: $neutral-100;
			border: 1px solid $neutral-200;
			border-radius: $radius-md;
		}

		a:focus-visible { outline: 2px solid $primary-500; }
		img { width: 100%; height: 100%; object-fit: cover; }
		&__name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: $neutral-800; }
		&__size { color: $neutral-500; }
	}
</style>
