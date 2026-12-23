<script lang="ts">
	import type { UnitRun } from '#lib/api/types';
	import { contextLabel, contextNearlyFull, contextShare } from '#lib/work/run';

	let { run }: { run: UnitRun } = $props();

	const share = $derived(contextShare(run));
	const full = $derived(contextNearlyFull(share));
</script>

<div class="context" class:context--full={full}>
	<span class="context__label">
		{contextLabel(run)}
		{#if full}<span class="context__warning">Nearly full</span>{/if}
	</span>
	{#if share !== null}
		<div
			class="context__track"
			role="meter"
			aria-label="Context used"
			aria-valuemin="0"
			aria-valuemax="100"
			aria-valuenow={share}
			aria-valuetext={contextLabel(run)}
		>
			<div class="context__fill" style:width="{share}%"></div>
		</div>
	{/if}
</div>

<style lang="scss">
	.context {
		display: flex;
		flex-direction: column;
		gap: $space-1;
		min-width: 10rem;
		font-variant-numeric: tabular-nums;

		&__label {
			display: flex;
			flex-wrap: wrap;
			justify-content: space-between;
			gap: 0 $space-3;
		}

		&__warning {
			font-size: $text-xs;
			color: $warning-700;
		}

		&__track {
			height: 0.5rem;
			overflow: hidden;
			background: $neutral-200;
			border-radius: $radius-full;
		}

		&__fill {
			min-width: 0.5rem;
			height: 100%;
			background: $primary-600;
			border-radius: $radius-full;
		}

		&--full .context__fill { background: $warning-700; }
	}
</style>
