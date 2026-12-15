<script lang="ts">
	import type { Unit } from '#lib/api/types';
	import ContextMenu, { type MenuItem } from '#lib/components/work/ContextMenu.svelte';
	import { menuAnchor, type Point } from '#lib/work/contextMenu';
	import KindMenu from '#lib/components/work/KindMenu.svelte';
	import Spinner from '#lib/components/Spinner.svelte';
	import {
		addTerminal,
		removeTerminal,
		sessionStore,
		startSession,
		stopSession
	} from '#lib/stores/sessions.svelte';
	import { canStart, canStop, unitStatus } from '#lib/work/session';
	import { activityLabel, chosenTerminal, kindLabel, terminalNames } from '#lib/work/terminals';

	let menu = $state<{ at: Point; label: string; items: MenuItem[] } | null>(null);

	function openMenu(event: MouseEvent, label: string, items: MenuItem[]) {
		event.preventDefault();
		event.stopPropagation();
		const target = event.currentTarget as HTMLElement;
		menu = { at: menuAnchor(event, target.getBoundingClientRect()), label, items };
	}

	function workerMenu(event: MouseEvent) {
		const items: MenuItem[] = [];
		if (canStart(session)) {
			items.push({ label: 'Start worker', onselect: () => startSession(unit.id) });
		}
		if (canStop(session)) {
			items.push({ label: 'Stop worker', danger: true, onselect: () => stopSession(unit.id) });
		}
		items.push({ label: 'Delete worker', danger: true, onselect: () => ondelete(unit) });
		openMenu(event, `Worker ${unit.title}`, items);
	}

	function terminalMenu(event: MouseEvent, id: string, name: string) {
		openMenu(event, name, [
			{ label: 'Close terminal', danger: true, onselect: () => removeTerminal(unit.id, id) }
		]);
	}

	const STATUS_LABELS = {
		idle: 'Stopped',
		starting: 'Starting',
		ready: 'Ready',
		failed: 'Failed'
	};

	interface Props {
		ondelete: (unit: Unit) => void;
		unit: Unit;
		selected: boolean;
		terminalId: string | null;
	}

	let { unit, selected, terminalId, ondelete }: Props = $props();

	const session = $derived(sessionStore.byUnit[unit.id] ?? null);
	const status = $derived(unitStatus(session));
	const busy = $derived(sessionStore.busy[unit.id] ?? false);
	const loaded = $derived(unit.id in sessionStore.byUnit);
	const bench = $derived(sessionStore.terminals[unit.id] ?? null);
	const names = $derived(bench ? terminalNames(bench.terminals) : {});
	const current = $derived(
		selected && bench ? (chosenTerminal(bench.terminals, terminalId)?.id ?? null) : null
	);
</script>

<div class="worker" class:worker--on={selected}>
<div class="unit" role="presentation" oncontextmenu={workerMenu}>
	<a
		href="/workbench?unit={unit.id}"
		class="unit__link"
		aria-current={selected ? 'page' : undefined}
	>
		<span class="unit__state unit__state--{status}" title={STATUS_LABELS[status]} role="img" aria-label={STATUS_LABELS[status]}>
			{#if status === 'starting'}
				<Spinner size="sm" />
			{:else if status === 'failed'}
				<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" aria-hidden="true">
					<path d="M12 5v9M12 19v.01" />
				</svg>
			{/if}
		</span>
		<span class="unit__title">{unit.title}</span>
	</a>
	{#if bench}
		<KindMenu
			kinds={bench.kinds}
			label="New terminal in {unit.title}"
			onpick={(kind) => addTerminal(unit.id, kind)}
		/>
	{/if}
	{#if loaded && canStart(session)}
		<button
			type="button"
			class="unit__action"
			aria-label="Start {unit.title}"
			title="Start"
			disabled={busy}
			onclick={() => startSession(unit.id)}
		>
			<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5v14l11-7z" /></svg>
		</button>
	{:else if loaded && canStop(session)}
		<button
			type="button"
			class="unit__action unit__action--stop"
			aria-label="Stop {unit.title}"
			title="Stop"
			disabled={busy}
			onclick={() => stopSession(unit.id)}
		>
			<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
				<rect x="5" y="5" width="14" height="14" rx="2" />
			</svg>
		</button>
	{/if}
</div>

{#if bench}
	<ul class="terminals" aria-label="Terminals of {unit.title}">
		{#each bench.terminals as terminal (terminal.id)}
			<li
				class="terminal"
				class:terminal--on={terminal.id === current}
				oncontextmenu={(event) => terminalMenu(event, terminal.id, names[terminal.id].full)}
			>
				<a
					href="/workbench?unit={unit.id}&terminal={terminal.id}"
					class="terminal__link"
					aria-current={terminal.id === current ? 'page' : undefined}
				>
					<span
						class="terminal__mark terminal__mark--{terminal.activity}"
						title={activityLabel(terminal.activity)}
						role="img"
						aria-label={activityLabel(terminal.activity)}
					>
						{#if terminal.activity === 'working'}<Spinner size="sm" />{/if}
					</span>
					<svg class="terminal__kind" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
						{#if terminal.kind === 'shell'}
							<path d="M4 17l6-5-6-5M12 19h8" />
						{:else}
							<path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z" />
						{/if}
					</svg>
					<span class="terminal__name" title={names[terminal.id].full}>{names[terminal.id].label}</span>
					{#if names[terminal.id].rank}
						<span class="terminal__rank">{names[terminal.id].rank}</span>
					{/if}
				</a>
				<button
					type="button"
					class="terminal__close"
					aria-label="Close {names[terminal.id].full}"
					title="Close"
					onclick={() => removeTerminal(unit.id, terminal.id)}
				>
					<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
						<path d="M6 6l12 12M18 6L6 18" />
					</svg>
				</button>
			</li>
		{/each}
	</ul>
{/if}
</div>

{#if menu}
	<ContextMenu at={menu.at} items={menu.items} label={menu.label} onclose={() => (menu = null)} />
{/if}

<style lang="scss">
	.worker {
		position: relative;
		background: $neutral-0;
		border: 1px solid $neutral-200;
		border-radius: $radius-xl;
		box-shadow: $shadow-sm;

		&--on {
			border-color: $primary-300;
			box-shadow: 0 0 0 1px $primary-300;
		}
	}

	.unit {
		display: flex;
		align-items: center;
		gap: $space-1;
		background: $neutral-0;
		border-radius: $radius-xl;

		&:hover { background: $neutral-50; }

		&__link {
			display: flex;
			flex: 1;
			align-items: center;
			gap: $space-2;
			min-width: 0;
			padding: $space-2 $space-3;
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
			text-decoration: none;
			border-radius: $radius-lg;

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: -2px;
			}
		}

		&__title {
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}

		&__state {
			display: inline-flex;
			flex-shrink: 0;
			align-items: center;
			justify-content: center;
			width: 1rem;
			height: 1rem;
			color: $neutral-300;

			&::before {
				content: '';
				width: 0.5rem;
				height: 0.5rem;
				border-radius: 50%;
				background: currentColor;
			}

			&--ready { color: $success-500; }
			&--idle::before {
				background: transparent;
				box-shadow: inset 0 0 0 2px currentColor;
			}
			&--starting {
				color: $primary-600;
				&::before { content: none; }
			}
			&--failed {
				color: $error-600;
				&::before { content: none; }

				svg { width: 1rem; height: 1rem; }
			}
		}

		&__action {
			display: inline-flex;
			flex-shrink: 0;
			align-items: center;
			justify-content: center;
			width: 2rem;
			height: 2rem;
			margin-right: $space-1;
			padding: 0;
			color: $primary-600;
			background: transparent;
			border: 0;
			border-radius: $radius-md;
			cursor: pointer;

			svg { width: 1.125rem; height: 1.125rem; }

			&:hover:not(:disabled) { background: $neutral-200; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}

			&:disabled { opacity: 0.5; cursor: not-allowed; }

			&--stop { color: $neutral-600; }
			&--stop:hover:not(:disabled) { color: $error-600; }
		}
	}

	.terminals {
		display: flex;
		flex-direction: column;
		gap: 1px;
		margin: 0;
		padding: $space-1;
		list-style: none;
		background: $neutral-50;
		border-top: 1px solid $neutral-200;
		border-radius: 0 0 $radius-xl $radius-xl;
	}

	.terminal {
		display: flex;
		align-items: center;
		border-radius: $radius-md;

		&:hover { background: $neutral-100; }

		&--on,
		&--on:hover { background: $primary-50; }

		&__kind {
			flex-shrink: 0;
			width: 0.875rem;
			height: 0.875rem;
			color: $neutral-500;
		}

		&--on &__kind { color: $primary-600; }

		&__link {
			display: flex;
			flex: 1;
			align-items: center;
			gap: $space-2;
			min-width: 0;
			padding: $space-1 $space-2;
			font-size: $text-xs;
			color: $neutral-600;
			text-decoration: none;
			border-radius: $radius-md;

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}
		}

		&--on &__link { color: $primary-700; }

		&__name {
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}

		&__rank { flex-shrink: 0; }

		&__mark {
			display: inline-flex;
			flex-shrink: 0;
			align-items: center;
			justify-content: center;
			width: 1rem;
			height: 1rem;

			&::before {
				content: '';
				width: 0.5rem;
				height: 0.5rem;
				border-radius: 50%;
				background: $success-500;
			}

			&--working { color: $warning-500; }
			&--working::before { content: none; }
		}

		&__close {
			display: inline-flex;
			align-items: center;
			justify-content: center;
			width: 1.5rem;
			height: 1.5rem;
			margin-right: $space-1;
			padding: 0;
			color: $neutral-500;
			background: transparent;
			border: 0;
			border-radius: $radius-md;
			cursor: pointer;

			svg { width: 0.875rem; height: 0.875rem; }

			&:hover { color: $neutral-700; background: $neutral-200; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 2px;
			}
		}
	}
</style>
