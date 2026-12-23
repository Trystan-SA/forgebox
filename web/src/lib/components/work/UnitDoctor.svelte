<script lang="ts">
	import { onMount } from 'svelte';
	import type { Diagnosis, DoctorProvider } from '#lib/api/types';
	import { askDiagnosis, listDiagnoses, listDoctorProviders } from '#lib/api/client';
	import LoadError from '#lib/components/LoadError.svelte';
	import Spinner from '#lib/components/Spinner.svelte';
	import {
		adviceGroups,
		chosenModel,
		chosenProvider,
		diagnosisPrice,
		diagnosisTokens,
		examinedBy,
		examining,
		targetLabel
	} from '#lib/work/doctor';
	import { failureMessage } from '#lib/work/errors';
	import { formatAt } from '#lib/work/journal';

	let { unitId, refusal, onclose }: { unitId: string; refusal: string; onclose: () => void } = $props();

	let providers = $state<DoctorProvider[] | null>(null);
	let diagnoses = $state<Diagnosis[] | null>(null);
	let loadError = $state('');
	let askError = $state('');
	let pickedProvider = $state('');
	let pickedModel = $state<string | null>(null);
	let pickedDiagnosis = $state('');
	let asking = $state(false);
	let root = $state<HTMLElement>();

	const provider = $derived(chosenProvider(providers ?? [], pickedProvider));
	const model = $derived(chosenModel(provider, pickedModel));
	const running = $derived(examining(diagnoses ?? []));
	const shown = $derived(diagnoses?.find((d) => d.id === pickedDiagnosis) ?? diagnoses?.[0]);
	const groups = $derived(adviceGroups(shown?.advice ?? []));
	const blocked = $derived(refusal || (running ? 'A diagnosis is already running' : ''));

	async function load() {
		try {
			[providers, diagnoses] = await Promise.all([listDoctorProviders(), listDiagnoses(unitId)]);
			loadError = '';
		} catch (err) {
			loadError = failureMessage('Doctor not loaded', err);
		}
	}

	onMount(() => {
		root?.scrollIntoView({ block: 'nearest' });
		void load();
		let reading = false;
		const timer = setInterval(async () => {
			if (reading || !examining(diagnoses ?? [])) return;
			reading = true;
			await load();
			reading = false;
		}, 3000);
		return () => clearInterval(timer);
	});

	async function examine(event: SubmitEvent) {
		event.preventDefault();
		if (!provider) return;
		asking = true;
		askError = '';
		try {
			const asked = await askDiagnosis(unitId, provider.id, model);
			diagnoses = [asked, ...(diagnoses ?? [])];
			pickedDiagnosis = '';
		} catch (err) {
			askError = failureMessage('Not examined', err);
		} finally {
			asking = false;
		}
	}
</script>

<section class="doctor" aria-label="Doctor" bind:this={root}>
	<header class="doctor__head">
		<h2 class="doctor__title">Doctor</h2>
		<button type="button" class="btn-ghost" title="Back to the runs" onclick={onclose}>Close</button>
	</header>
	{#if loadError}
		<LoadError message={loadError} onaction={load} />
	{/if}
	{#if providers === null || diagnoses === null}
		{#if !loadError}<p class="doctor__note">Loading</p>{/if}
	{:else}
		{#if provider}
			<form class="doctor__form" onsubmit={examine}>
				<label class="doctor__field">
					<span>Provider</span>
					<select class="doctor__input" value={provider.id} onchange={(event) => { pickedProvider = event.currentTarget.value; pickedModel = null; }}>
						{#each providers as option (option.id)}
							<option value={option.id}>{option.label}</option>
						{/each}
					</select>
				</label>
				<label class="doctor__field">
					<span>Model</span>
					<select class="doctor__input" value={model} onchange={(event) => (pickedModel = event.currentTarget.value)}>
						{#each provider.models as option (option.id)}
							<option value={option.id}>{option.label}</option>
						{/each}
					</select>
				</label>
				<button type="submit" class="btn-primary" title={blocked || 'Send this request and its runs to the provider for advice'} disabled={asking || !!blocked}>Examine</button>
			</form>
			{#if refusal}<p class="doctor__note">{refusal}</p>{/if}
		{:else}
			<p class="doctor__note">To examine, connect Claude or add a provider in <a href="/settings?tab=providers">Settings</a>.</p>
		{/if}
		{#if askError}
			<p class="doctor__error" role="alert">{askError}</p>
		{/if}

		{#if diagnoses.length > 1}
			<label class="doctor__field">
				<span>Diagnosis</span>
				<select class="doctor__input" value={shown?.id} onchange={(event) => (pickedDiagnosis = event.currentTarget.value)}>
					{#each diagnoses as option (option.id)}
						<option value={option.id}>{formatAt(option.created_at)} · {examinedBy(option)}</option>
					{/each}
				</select>
			</label>
		{/if}

		{#if shown}
			<p class="doctor__meta">
				<span>{examinedBy(shown)}</span>
				<span>{formatAt(shown.created_at)}</span>
				{#if shown.status !== 'running'}
					<span>{diagnosisTokens(shown)}</span>
					<span>Price: {diagnosisPrice(shown)}</span>
				{/if}
			</p>
			{#if shown.status === 'running'}
				<p class="doctor__running" role="status"><Spinner size="sm" /><span>Examining</span></p>
			{:else if shown.status === 'failed'}
				<p class="doctor__error" role="alert">{shown.error}</p>
			{:else}
				<p class="doctor__summary">{shown.summary}</p>
				{#each groups as group (group.axis)}
					<h3 class="doctor__axis">{group.label}</h3>
					<ul class="doctor__list">
						{#each group.items as advice, at (at)}
							<li class="doctor__advice">
								<h4>{advice.title}</h4>
								<p class="doctor__target">{targetLabel(advice)}</p>
								<dl>
									<dt>Because</dt>
									<dd>{advice.evidence}</dd>
									<dt>Do</dt>
									<dd>{advice.action}</dd>
								</dl>
							</li>
						{/each}
					</ul>
				{:else}
					<p class="doctor__note">Nothing to improve was found.</p>
				{/each}
			{/if}
		{/if}
	{/if}
</section>

<style lang="scss">
	.doctor {
		@include card;
		display: flex;
		flex-direction: column;
		gap: $space-3;
		min-height: 0;
		padding: $space-4;
		overflow-wrap: anywhere;

		@include lg {
			flex: 1;
			min-height: 20rem;
			overflow-y: auto;
			@include scrollbar-thin;
		}

		a {
			color: $primary-700;
			text-decoration: underline;

			&:focus-visible { outline: 2px solid $primary-500; outline-offset: 2px; }
		}

		&__head {
			display: flex;
			align-items: center;
			justify-content: space-between;
			gap: $space-3;
		}

		&__title {
			font-size: $text-base;
			font-weight: $font-bold;
			color: $neutral-900;
		}

		&__form {
			display: flex;
			flex-wrap: wrap;
			align-items: flex-end;
			gap: $space-3;
		}

		&__field {
			display: flex;
			flex-direction: column;
			gap: $space-1;
			font-size: $text-xs;
			font-weight: $font-medium;
			color: $neutral-700;
		}

		&__input {
			@include input-base;
			width: auto;
			max-width: 100%;
		}

		&__note { color: $neutral-500; }

		&__error {
			padding: $space-3;
			color: $error-700;
			white-space: pre-wrap;
			background: $error-50;
			border: 1px solid $error-100;
			border-radius: $radius-lg;
		}

		&__meta {
			display: flex;
			flex-wrap: wrap;
			gap: $space-1 $space-3;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__running {
			display: flex;
			align-items: center;
			gap: $space-2;
			color: $primary-700;
		}

		&__summary { color: $neutral-900; }

		&__axis {
			font-size: $text-sm;
			font-weight: $font-bold;
			color: $neutral-900;
		}

		&__list {
			display: flex;
			flex: none;
			flex-direction: column;
			gap: $space-2;
			margin: 0;
			padding: 0;
			list-style: none;
		}

		&__advice {
			padding: $space-3;
			border: 1px solid $neutral-200;
			border-radius: $radius-lg;

			h4 {
				font-size: $text-sm;
				font-weight: $font-semibold;
				color: $neutral-900;
			}

			dl {
				display: grid;
				grid-template-columns: auto 1fr;
				gap: $space-1 $space-3;
				margin: $space-2 0 0;
			}

			dt { color: $neutral-500; }
			dd { margin: 0; white-space: pre-wrap; }
		}

		&__target {
			font-size: $text-xs;
			color: $neutral-500;
		}
	}
</style>
