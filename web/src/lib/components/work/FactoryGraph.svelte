<script lang="ts">
	import { stateLabel, type Station } from '$lib/work/units';

	interface Props {
		stations: Station[];
		selected: string | null;
		onselect: (id: string) => void;
	}

	let { stations, selected, onselect }: Props = $props();
</script>

<ol class="graph">
	{#each stations as station (station.id)}
		<li class="graph__col">
			<div class="graph__node" class:graph__node--exit={station.exit}>{station.name}</div>
			{#if station.units.length > 0}
				<ul class="graph__units">
					{#each station.units as unit (unit.id)}
						<li>
							<button
								type="button"
								class="chip chip--{unit.state}"
								class:chip--on={unit.id === selected}
								aria-pressed={unit.id === selected}
								onclick={() => onselect(unit.id)}
							>
								<span class="chip__title">{unit.title}</span>
								<span class="chip__state">{stateLabel(unit.state)}</span>
							</button>
						</li>
					{/each}
				</ul>
			{/if}
		</li>
	{/each}
</ol>

<style lang="scss">
	$node-height: 3.5rem;
	$gap: $space-8;
	$rail: $neutral-300;

	.graph {
		display: flex;
		flex-direction: column;
		gap: $gap;
		margin: 0;
		padding: $space-1;
		list-style: none;

		@include md {
			flex-direction: row;
			align-items: flex-start;
			overflow-x: auto;
		}

		&__col {
			position: relative;
			display: flex;
			flex-direction: column;
			gap: $space-3;

			@include md { flex: 0 0 11rem; }

			& + &::before,
			& + &::after {
				content: '';
				position: absolute;
			}

			& + &::before {
				top: -$gap;
				left: $space-6;
				width: 2px;
				height: calc(#{$gap} - 6px);
				background: $rail;

				@include md {
					top: calc(#{$node-height} / 2 - 1px);
					left: -$gap;
					width: calc(#{$gap} - 6px);
					height: 2px;
				}
			}

			& + &::after {
				top: -6px;
				left: calc(#{$space-6} - 4px);
				border-top: 6px solid $rail;
				border-left: 5px solid transparent;
				border-right: 5px solid transparent;

				@include md {
					top: calc(#{$node-height} / 2 - 5px);
					left: -6px;
					border-top: 5px solid transparent;
					border-bottom: 5px solid transparent;
					border-left: 6px solid $rail;
					border-right: 0;
				}
			}
		}

		&__node {
			@include card;
			@include flex-center;
			height: $node-height;
			padding: 0 $space-3;
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
			text-align: center;

			&--exit {
				border-color: $success-600;
				color: $success-700;
			}
		}

		&__units {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			margin: 0;
			padding: 0;
			list-style: none;
		}
	}

	.chip {
		--tone: #{$neutral-600};
		display: flex;
		flex-direction: column;
		gap: 2px;
		width: 100%;
		padding: $space-2 $space-3;
		text-align: left;
		background: $neutral-0;
		border: 1px solid var(--tone);
		border-radius: $radius-lg;
		cursor: pointer;
		transition: box-shadow $transition-fast;

		&--in_progress { --tone: #{$primary-600}; }
		&--waiting { --tone: #{$warning-700}; }
		&--stalled { --tone: #{$neutral-600}; }
		&--rejected { --tone: #{$error-700}; }
		&--done { --tone: #{$success-700}; }

		&--on { box-shadow: 0 0 0 3px color-mix(in srgb, var(--tone) 30%, transparent); }

		&:focus-visible {
			outline: 2px solid $primary-500;
			outline-offset: 2px;
		}

		&__title {
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-900;
		}

		&__state {
			font-family: $font-mono;
			font-size: $text-xs;
			color: var(--tone);
		}
	}
</style>
