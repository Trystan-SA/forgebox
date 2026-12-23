<script lang="ts">
	import Spinner from '#lib/components/Spinner.svelte';
	import { STEP_LABELS, STEP_MARKS, type Step } from '#lib/work/steps';

	interface Props {
		steps: Step[];
		shown: string;
		onshow: (runId: string) => void;
	}

	let { steps, shown, onshow }: Props = $props();
</script>

{#snippet content(step: Step)}
	<span class="step__mark" aria-hidden="true">
		{#if step.state === 'running'}<Spinner size="sm" />{:else}{STEP_MARKS[step.state]}{/if}
	</span>
	<span class="step__text">
		<span class="step__name" title={step.name}>{step.name}</span>
		<span class="step__state">{STEP_LABELS[step.state]}{step.runs > 1 ? ` · ${step.runs} runs` : ''}</span>
	</span>
{/snippet}

<ol class="trail" aria-label="Steps of the run">
	{#each steps as step (step.lineId)}
		<li class="trail__item" aria-current={step.current ? 'step' : undefined}>
			{#if step.runId}
				<button type="button" class="step step--{step.state}" class:step--current={step.current} title="Show the last run of {step.name}" aria-pressed={step.lineId === shown} onclick={() => onshow(step.runId)}>
					{@render content(step)}
				</button>
			{:else}
				<div class="step step--{step.state}" class:step--current={step.current}>
					{@render content(step)}
				</div>
			{/if}
		</li>
	{/each}
</ol>

<style lang="scss">
	.trail {
		display: flex;
		flex: none;
		flex-wrap: wrap;
		align-items: center;
		gap: $space-2 0;
		margin: 0;
		padding: 0;
		list-style: none;

		&__item {
			display: flex;
			align-items: center;

			& + &::before {
				content: '';
				width: $space-6;
				height: 2px;
				background: $neutral-300;
			}
		}
	}

	.step {
		display: flex;
		align-items: center;
		gap: $space-2;
		min-width: 9rem;
		max-width: 16rem;
		padding: $space-1 $space-3 $space-1 $space-2;
		text-align: left;
		color: $neutral-700;
		background: $neutral-0;
		border: 1px solid $neutral-200;
		border-radius: $radius-lg;

		&__mark {
			@include flex-center;
			flex: none;
			width: 1.5rem;
			height: 1.5rem;
			font-size: $text-xs;
			font-weight: $font-bold;
			background: $neutral-100;
			border-radius: $radius-full;
		}

		&__text {
			display: flex;
			flex-direction: column;
			min-width: 0;
		}

		&__name {
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
			@include truncate;
		}

		&__state {
			font-size: $text-xs;
			color: $neutral-600;
		}

		&--done &__mark { color: $success-700; background: $success-50; }
		&--failed &__mark { color: $error-700; background: $error-50; }
		&--waiting &__mark,
		&--paused &__mark { color: $warning-700; background: $warning-50; }
		&--running &__mark,
		&--starting &__mark { color: $primary-700; background: $primary-50; }

		&--todo {
			border-style: dashed;

			.step__name { font-weight: $font-medium; color: $neutral-600; }
		}

		&--current {
			border-width: 2px;
			border-color: $primary-600;
			background: $primary-50;
		}

		&--current.step--failed { border-color: $error-700; background: $error-50; }
		&--current.step--waiting,
		&--current.step--paused { border-color: $warning-700; background: $warning-50; }
	}

	button.step {
		cursor: pointer;

		&:hover { box-shadow: $shadow-sm; }
		&:focus-visible { outline: 2px solid $primary-500; outline-offset: 2px; }
		&[aria-pressed='true'] .step__name { text-decoration: underline; text-underline-offset: 3px; }
	}
</style>
