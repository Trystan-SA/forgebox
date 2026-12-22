<script lang="ts">
	import type { Unit } from '#lib/api/types';
	import { flying } from '#lib/work/flight';
	import { canRelaunch, stateLabel } from '#lib/work/units';

	interface Props {
		units: Unit[];
		lineOf: (unit: Unit) => string;
		selected: string | null;
		onselect: (id: string) => void;
		busy: boolean;
		onrelaunch: (unit: Unit) => void;
	}

	let { units, lineOf, selected, onselect, busy, onrelaunch }: Props = $props();
</script>

{#if units.length > 0}
	<section class="attention" aria-labelledby="attention-title">
		<h2 class="attention__heading" id="attention-title">Needs attention ({units.length})</h2>
		<ul class="attention__list">
			{#each units as unit (unit.id)}
				<li>
					<button
						type="button"
						use:flying={unit.id}
						class="row row--{unit.state}"
						class:row--on={unit.id === selected}
						aria-pressed={unit.id === selected}
						title={unit.title}
						onclick={() => onselect(unit.id)}
					>
						<span class="row__title">{unit.title}</span>
						<span class="row__state">{[stateLabel(unit.state), lineOf(unit)].filter(Boolean).join(' · ')}</span>
						{#if unit.reason}
							<span class="row__reason">{unit.reason}</span>
						{/if}
					</button>
					{#if canRelaunch(unit)}
						<button
							type="button"
							class="btn-secondary attention__relaunch"
							disabled={busy}
							aria-label="Relaunch {unit.title}"
							onclick={() => onrelaunch(unit)}
						>
							Relaunch
						</button>
					{/if}
				</li>
			{/each}
		</ul>
	</section>
{/if}

<style lang="scss">
	.attention {
		@include card;
		position: absolute;
		z-index: 4;
		top: 3.75rem;
		right: $space-3;
		display: flex;
		flex-direction: column;
		width: min(16rem, calc(100% - #{$space-6}));
		max-height: calc(100% - 15rem);
		min-height: 8rem;

		&__heading {
			padding: $space-2 $space-3;
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
			border-bottom: 1px solid $neutral-200;
		}

		&__list {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			margin: 0;
			padding: $space-2;
			overflow-y: auto;
			list-style: none;
		}

		&__relaunch {
			width: 100%;
			justify-content: center;
			margin-top: $space-1;
			padding-block: $space-1;
			font-size: $text-xs;
		}
	}

	.row {
		--tone: #{$neutral-600};
		display: flex;
		flex-direction: column;
		width: 100%;
		padding: $space-1 $space-2;
		text-align: left;
		line-height: 1.35;
		background: $neutral-0;
		border: 1px solid var(--tone);
		border-bottom-width: 3px;
		border-radius: $radius-md;
		cursor: pointer;

		&--waiting { --tone: #{$warning-700}; }

		&:hover { background: $neutral-50; }

		&--on { box-shadow: 0 0 0 3px color-mix(in srgb, var(--tone) 30%, transparent); }

		&:focus-visible {
			outline: 2px solid $primary-500;
			outline-offset: 2px;
		}

		> span { flex-shrink: 0; }

		&__title {
			font-size: $text-xs;
			font-weight: $font-medium;
			color: $neutral-900;
			@include truncate;
		}

		&__state {
			font-size: $text-xs;
			color: var(--tone);
			@include truncate;
		}

		&__reason {
			display: -webkit-box;
			overflow: hidden;
			font-size: $text-xs;
			color: $neutral-500;
			-webkit-box-orient: vertical;
			-webkit-line-clamp: 2;
			line-clamp: 2;
		}
	}
</style>
