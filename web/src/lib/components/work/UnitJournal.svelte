<script lang="ts">
	import type { Factory, UnitAttachment, UnitRecord } from '#lib/api/types';
	import { attachmentUrl, listAttachments, listJournal } from '#lib/api/client';
	import { sizeLabel } from '#lib/work/form';
	import LoadError from '#lib/components/LoadError.svelte';
	import { failureMessage } from '#lib/work/errors';
	import { atBottom } from '#lib/work/run';
	import { detail, elapsed, formatAt, isRaw, kindLabel } from '#lib/work/journal';

	interface Props {
		unitId: string;
		version: string;
		factories: Factory[];
	}

	let { unitId, version, factories }: Props = $props();

	const opened = $derived(unitId);
	let records = $state<UnitRecord[] | null>(null);
	let error = $state('');
	let loaded = '';
	let attachments = $state<UnitAttachment[]>([]);
	let shots = $state<Record<string, string>>({});
	let shotError = $state('');

	let list = $state<HTMLOListElement>();
	let following = true;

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

<section class="journal" aria-label="Journal">
	<h3 class="journal__title">Journal</h3>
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
			{#each records as record, index (record.id)}
				<li class="record record--{record.kind}">
					<div class="record__head">
						<time class="record__at" datetime={record.at}>{formatAt(record.at)}</time>
						{#if index > 0}
							<span class="record__since">{elapsed(records[0].at, record.at)}</span>
						{/if}
						<span class="record__kind">{kindLabel(record.kind)}</span>
						{#if detail(record, factories)}
							<span class="record__detail">{detail(record, factories)}</span>
						{/if}
						{#if record.actor}
							<span class="record__actor">{record.actor}</span>
						{/if}
					</div>
					{#if record.text}
						{#if record.kind === 'result'}
							<details class="record__more">
								<summary>{record.text.split('\n')[0]}</summary>
								<pre class="record__text record__text--raw">{record.text}</pre>
							</details>
						{:else if isRaw(record.kind)}
							<pre class="record__text record__text--raw">{record.text}</pre>
						{:else}
							<p class="record__text">{record.text}</p>
						{/if}
					{/if}
				</li>
			{/each}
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
		flex-direction: column;
		gap: $space-2;
		min-height: 0;

		&__title {
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-700;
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
			flex-direction: column;
			max-height: 20rem;
			margin: 0;
			padding: 0;
			overflow-y: auto;
			list-style: none;
			border: 1px solid $neutral-200;
			border-radius: $radius-lg;
		}
	}

	.record {
		display: flex;
		flex-direction: column;
		gap: $space-1;
		padding: $space-2 $space-3;
		border-left: 3px solid $neutral-300;

		& + & { border-top: 1px solid $neutral-100; }

		&--failed { border-left-color: $error-600; background: $error-50; }
		&--thought { border-left-color: $info-500; background: $info-50; }
		&--action { border-left-color: $neutral-600; }

		&__more summary {
			@include truncate;
			cursor: pointer;
			font-family: $font-mono;
			font-size: $text-xs;
			color: $neutral-600;

			&:focus-visible { outline: 2px solid $primary-500; }
		}
		&--output { border-left-color: $success-600; }
		&--state, &--moved { border-left-color: $primary-500; }

		&__head {
			display: flex;
			flex-wrap: wrap;
			align-items: baseline;
			gap: $space-1 $space-3;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__at { font-family: $font-mono; }

		&__kind {
			font-weight: $font-semibold;
			color: $neutral-800;
		}

		&__detail { color: $neutral-700; }

		&__text {
			margin: 0;
			font-size: $text-sm;
			color: $neutral-800;
			white-space: pre-wrap;
			overflow-wrap: anywhere;

			&--raw {
				padding: $space-2;
				font-family: $font-mono;
				font-size: $text-xs;
				background: $neutral-50;
				border-radius: $radius-md;
			}
		}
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
