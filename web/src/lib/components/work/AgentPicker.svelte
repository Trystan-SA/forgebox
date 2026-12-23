<script lang="ts">
	import type { HarnessInfo, HarnessKind } from '#lib/api/types';
	import { HARNESS_ICONS } from '#lib/work/icons';
	import { barsOf, modelsOf, ratingText, summaryOf } from '#lib/work/agent';

	interface Props {
		harnesses: HarnessInfo[];
		harness: HarnessKind | null;
		model: string;
		invalid?: boolean;
		onchange: (choice: { harness: HarnessKind; model: string }) => void;
	}

	let { harnesses, harness, model, invalid = false, onchange }: Props = $props();

	const TIP_DELAY = 600;
	const DEFAULT_NOTE = 'The harness picks its own default model.';

	let open = $state(false);
	let browsing = $state<HarnessKind | null>(null);
	let root = $state<HTMLElement | null>(null);
	let tip = $state<string | null>(null);
	let timer: ReturnType<typeof setTimeout> | undefined;

	const shown = $derived(browsing ?? harness ?? harnesses[0]?.id ?? null);
	const options = $derived([
		{ id: '', label: 'Default', note: DEFAULT_NOTE, cost: 0, intelligence: 0 },
		...modelsOf(harnesses, shown)
	]);

	function toggle() {
		open = !open;
		browsing = null;
		hideTip();
	}

	function showTip(id: string, delay: number) {
		clearTimeout(timer);
		timer = setTimeout(() => (tip = id), delay);
	}

	function hideTip() {
		clearTimeout(timer);
		tip = null;
	}

	function pick(id: string) {
		if (!shown) return;
		onchange({ harness: shown, model: id });
		open = false;
		hideTip();
	}

	function keydown(event: KeyboardEvent) {
		if (event.key === 'Escape' && open) {
			event.stopPropagation();
			open = false;
			hideTip();
			root?.querySelector<HTMLElement>('.agent__summary')?.focus();
		}
	}

	function outside(event: PointerEvent) {
		if (open && root && !root.contains(event.target as Node)) open = false;
	}
</script>

<svelte:window onpointerdown={outside} />

<div class="agent" bind:this={root} onkeydown={keydown} role="presentation">
	<button
		type="button"
		class="agent__summary"
		class:agent__summary--bad={invalid}
		aria-expanded={open}
		aria-haspopup="true"
		aria-label="Agent: {summaryOf(harnesses, harness, model)}"
		onclick={toggle}
	>
		{#if harness}
			<svg class="agent__logo" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
				<path d={HARNESS_ICONS[harness]} />
			</svg>
		{/if}
		<span class="agent__text">{summaryOf(harnesses, harness, model)}</span>
		<svg class="agent__chevron" class:agent__chevron--open={open} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
			<path d="M6 9l6 6 6-6" />
		</svg>
	</button>

	{#if open}
		<div class="agent__menu">
			<div class="agent__tabs" role="tablist" aria-label="Harness">
				{#each harnesses as h (h.id)}
					<button
						type="button"
						role="tab"
						class="agent__tab"
						class:agent__tab--on={shown === h.id}
						aria-selected={shown === h.id}
						aria-label={h.label}
						title={h.label}
						onclick={() => (browsing = h.id)}
					>
						<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d={HARNESS_ICONS[h.id]} /></svg>
						{#if shown === h.id}<span>{h.label}</span>{/if}
					</button>
				{/each}
			</div>
			<ul class="agent__models" role="listbox" aria-label="Model">
				{#each options as option (option.id)}
					{@const on = shown === harness && option.id === model}
					<li
						class="agent__option"
						class:agent__option--on={on}
						onpointerenter={() => showTip(option.id, TIP_DELAY)}
						onpointerleave={hideTip}
					>
						<button
							type="button"
							role="option"
							aria-selected={on}
							aria-describedby={tip === option.id ? 'agent-tip' : undefined}
							class="agent__choice"
							onfocus={() => showTip(option.id, TIP_DELAY)}
							onblur={hideTip}
							onclick={() => pick(option.id)}
						>
							<span class="agent__label">{option.label}</span>
							{#if option.id !== ''}
								<span class="agent__meters" role="img" aria-label={ratingText(option)}>
									<span class="meter" title="Intelligence">
										<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9.5 3A3.5 3.5 0 006 6.5a3.5 3.5 0 00-2 3.2 3.5 3.5 0 001.5 2.8A3.5 3.5 0 008 17.5a3 3 0 004 1.5V4.5A3 3 0 009.5 3z M14.5 3A3.5 3.5 0 0118 6.5a3.5 3.5 0 012 3.2 3.5 3.5 0 01-1.5 2.8 3.5 3.5 0 01-2.5 5 3 3 0 01-4 1.5" /></svg>
										{#each barsOf(option.intelligence) as on}<i class="meter__bar" class:meter__bar--on={on}></i>{/each}
									</span>
									<span class="meter" title="Cost">
										<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9" /><path d="M14.5 9.5c-.5-1-1.4-1.5-2.5-1.5-1.5 0-2.5.8-2.5 2s1 1.7 2.5 2 2.5.8 2.5 2-1 2-2.5 2c-1.1 0-2-.5-2.5-1.5 M12 6.5V8 M12 16v1.5" /></svg>
										{#each barsOf(option.cost) as on}<i class="meter__bar" class:meter__bar--on={on}></i>{/each}
									</span>
								</span>
							{/if}
						</button>
						{#if tip === option.id}
							<span class="agent__tip" role="tooltip" id="agent-tip">{option.note}</span>
						{/if}
					</li>
				{/each}
			</ul>
		</div>
	{/if}
</div>

<style lang="scss">
	.agent {
		display: flex;
		flex-direction: column;
		gap: $space-1;

		&__summary {
			@include input-base;
			display: flex;
			align-items: center;
			gap: $space-2;
			text-align: left;
			cursor: pointer;

			&:hover { border-color: $neutral-300; }
			&--bad { border-color: $solid-error-700; }
		}

		&__logo {
			flex: 0 0 auto;
			width: 1rem;
			height: 1rem;
			color: $neutral-700;
		}

		&__text {
			flex: 1 1 auto;
			min-width: 0;
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}

		&__chevron {
			flex: 0 0 auto;
			width: 1rem;
			height: 1rem;
			color: $neutral-500;
			transition: transform $transition-fast;

			&--open { transform: rotate(180deg); }
		}

		&__menu {
			display: flex;
			flex-direction: column;
			gap: $space-2;
			padding: $space-2;
			border: 1px solid $neutral-200;
			border-radius: $radius-md;
		}

		&__tabs {
			display: flex;
			gap: $space-1;
		}

		&__tab {
			display: flex;
			align-items: center;
			justify-content: center;
			gap: $space-1;
			flex: 0 0 auto;
			min-width: 0;
			padding: $space-1 $space-3;
			font-size: $text-xs;
			color: $neutral-600;
			background: transparent;
			border: 1px solid $neutral-200;
			border-radius: $radius-md;
			cursor: pointer;

			svg { flex: 0 0 auto; width: 0.875rem; height: 0.875rem; }
			span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

			&:hover { border-color: $neutral-300; }
			&:focus-visible { outline: 2px solid $primary-500; }

			&--on {
				flex: 1 1 auto;
				color: $primary-700;
				background: $primary-50;
				border-color: $primary-500;
			}
		}

		&__models {
			display: flex;
			flex-direction: column;
			gap: 2px;
			margin: 0;
			padding: 0;
			list-style: none;
		}

		&__option {
			position: relative;
			display: flex;
			align-items: center;
			border-radius: $radius-md;

			&:hover { background: $neutral-100; }
			&--on { background: $primary-50; }
		}

		&__choice {
			flex: 1 1 auto;
			min-width: 0;
			display: flex;
			align-items: center;
			gap: $space-2;
			padding: $space-2 $space-3;
			font-size: $text-sm;
			text-align: left;
			color: $neutral-900;
			background: transparent;
			border: none;
			border-radius: $radius-md;
			cursor: pointer;

			&:focus-visible { outline: 2px solid $primary-500; }
		}

		&__label {
			flex: 1 1 auto;
			min-width: 0;
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}

		&__meters {
			display: flex;
			flex: 0 0 auto;
			gap: $space-3;
		}

		&__tip {
			position: absolute;
			z-index: 10;
			top: calc(100% + #{$space-1});
			left: $space-2;
			right: $space-2;
			padding: $space-2 $space-3;
			font-size: $text-xs;
			font-weight: $font-normal;
			line-height: 1.4;
			color: $neutral-0;
			background: $neutral-900;
			border-radius: $radius-md;
			box-shadow: $shadow-md;
			pointer-events: none;
		}

		&__option--on &__choice { font-weight: $font-semibold; color: $primary-700; }
	}

	.meter {
		display: inline-flex;
		align-items: center;
		gap: 2px;
		color: $neutral-500;

		svg { width: 1rem; height: 1rem; margin-right: 2px; }

		&__bar {
			display: block;
			width: 0.3125rem;
			height: 0.75rem;
			background: $neutral-200;
			border-radius: 1px;

			&--on { background: $neutral-700; }
		}
	}
</style>
