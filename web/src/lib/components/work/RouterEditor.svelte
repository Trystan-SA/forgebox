<script lang="ts">
	import type { Router, RouterMode } from '#lib/api/types';
	import {
		MAX_ROUTES,
		MODES,
		OPS,
		keepOf,
		keepText,
		needsOperand,
		routeProblem,
		withRoute,
		withRouteAdded,
		withRouteRemoved,
		withTargetToggled
	} from '#lib/work/router';

	interface Props {
		router: Router;
		others: { id: string; name: string }[];
		onchange: (router: Router) => void;
		onmode: (mode: RouterMode) => void;
	}

	let { router, others, onchange, onmode }: Props = $props();
</script>

<div class="router">
	<div class="router__field">
		<span class="router__label" id="router-mode">Decides by</span>
		<div class="router__modes" role="radiogroup" aria-labelledby="router-mode">
			{#each MODES as mode (mode.value)}
				<label class="router__mode" class:router__mode--on={router.mode === mode.value}>
					<input
						type="radio"
						name="router-mode"
						value={mode.value}
						checked={router.mode === mode.value}
						onchange={() => onmode(mode.value)}
					/>
					<span>{mode.label}</span>
				</label>
			{/each}
		</div>
	</div>

	<ol class="router__routes" aria-label="Routes">
		{#each router.routes as route, index (index)}
			{@const problem = routeProblem(router, index)}
			<li class="route" class:route--bad={problem !== null}>
				<div class="route__head">
					<input
						class="route__name"
						aria-label="Route name"
						value={route.name}
						aria-invalid={problem !== null}
						oninput={(event) => onchange(withRoute(router, index, { name: event.currentTarget.value }))}
					/>
					<button
						type="button"
						class="route__remove"
						aria-label="Remove {route.name || 'route'}"
						onclick={() => onchange(withRouteRemoved(router, index))}
					>
						<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
							<path d="M6 6l12 12M18 6L6 18" />
						</svg>
					</button>
				</div>

				{#if router.mode === 'json' && route.condition}
					{@const condition = route.condition}
					<div class="route__test">
						<input
							aria-label="Path to read"
							placeholder="user.name"
							value={condition.path}
							oninput={(event) =>
								onchange(withRoute(router, index, { condition: { ...condition, path: event.currentTarget.value } }))}
						/>
						<select
							aria-label="Test"
							value={condition.op}
							onchange={(event) =>
								onchange(
									withRoute(router, index, {
										condition: { ...condition, op: event.currentTarget.value as typeof condition.op }
									})
								)}
						>
							{#each OPS as op (op.value)}
								<option value={op.value}>{op.label}</option>
							{/each}
						</select>
						{#if needsOperand(condition.op)}
							<input
								aria-label="Value"
								placeholder="bug"
								value={condition.value}
								oninput={(event) =>
									onchange(withRoute(router, index, { condition: { ...condition, value: event.currentTarget.value } }))}
							/>
						{/if}
					</div>
				{:else if router.mode === 'agent'}
					<textarea
						class="route__when"
						rows="2"
						aria-label="When to take this route"
						placeholder="The change needs a human look"
						value={route.when}
						oninput={(event) => onchange(withRoute(router, index, { when: event.currentTarget.value }))}
					></textarea>
				{/if}

				<fieldset class="route__group">
					<legend>Send to</legend>
					{#each others as other (other.id)}
						<label class="route__check">
							<input
								type="checkbox"
								checked={route.to.includes(other.id)}
								onchange={() => onchange(withRoute(router, index, { to: withTargetToggled(route.to, other.id) }))}
							/>
							<span>{other.name || 'Missing workflow'}</span>
						</label>
					{:else}
						<p class="route__note">No other node yet.</p>
					{/each}
				</fieldset>

				<div class="route__group">
					<label for="route-keep-{index}">Keep only</label>
					<textarea
						id="route-keep-{index}"
						rows="2"
						placeholder="title&#10;user.name"
						value={keepText(route.keep)}
						oninput={(event) => onchange(withRoute(router, index, { keep: keepOf(event.currentTarget.value) }))}
					></textarea>
					<p class="route__note">One path per line. Empty keeps everything.</p>
				</div>

				{#if problem}
					<p class="route__problem" role="alert">{problem}</p>
				{/if}
			</li>
		{/each}
	</ol>

	<button
		type="button"
		class="btn-secondary"
		disabled={router.routes.length >= MAX_ROUTES}
		onclick={() => onchange(withRouteAdded(router))}
	>
		Add a route
	</button>

	<fieldset class="route__group">
		<legend>Otherwise</legend>
		{#each others as other (other.id)}
			<label class="route__check">
				<input
					type="checkbox"
					checked={router.otherwise.includes(other.id)}
					onchange={() => onchange({ ...router, otherwise: withTargetToggled(router.otherwise, other.id) })}
				/>
				<span>{other.name || 'Missing workflow'}</span>
			</label>
		{:else}
			<p class="route__note">No other node yet.</p>
		{/each}
	</fieldset>
</div>

<style lang="scss">
	.router {
		display: flex;
		flex-direction: column;
		gap: $space-3;

		&__field {
			display: flex;
			flex-direction: column;
			gap: $space-1;
		}

		&__label {
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-700;
		}

		&__modes {
			display: grid;
			grid-template-columns: 1fr 1fr;
			gap: $space-1;
		}

		&__mode {
			display: flex;
			align-items: center;
			justify-content: center;
			gap: $space-2;
			padding: $space-2;
			font-size: $text-sm;
			color: $neutral-700;
			cursor: pointer;
			border: 1px solid $neutral-200;
			border-radius: $radius-md;

			input { accent-color: $primary-600; }

			&--on {
				color: $primary-700;
				background: $primary-50;
				border-color: $primary-500;
			}

			&:focus-within { outline: 2px solid $primary-500; outline-offset: 1px; }
		}

		&__routes {
			display: flex;
			flex-direction: column;
			gap: $space-3;
			margin: 0;
			padding: 0;
			list-style: none;
		}
	}

	.route {
		display: flex;
		flex-direction: column;
		gap: $space-2;
		padding: $space-3;
		border: 1px solid $neutral-200;
		border-radius: $radius-lg;

		&--bad { border-color: $error-100; }

		&__head {
			display: flex;
			align-items: center;
			gap: $space-2;
		}

		&__name {
			@include input-base;
			flex: 1 1 auto;
			min-width: 0;
			font-weight: $font-medium;
		}

		&__remove {
			display: inline-flex;
			align-items: center;
			justify-content: center;
			flex: 0 0 auto;
			width: 1.75rem;
			height: 1.75rem;
			padding: 0;
			color: $neutral-500;
			background: transparent;
			border: none;
			border-radius: $radius-md;
			cursor: pointer;

			svg { width: 1rem; height: 1rem; }

			&:hover { color: $error-700; background: $error-50; }
			&:focus-visible { outline: 2px solid $primary-500; }
		}

		&__test {
			display: flex;
			flex-direction: column;
			gap: $space-1;

			input, select { @include input-base; }
		}

		&__when, &__group textarea {
			@include input-base;
			resize: vertical;
		}

		&__group {
			display: flex;
			flex-direction: column;
			gap: $space-1;
			min-width: 0;
			margin: 0;
			padding: 0;
			border: none;

			legend, label:not(.route__check) {
				padding: 0;
				font-size: $text-xs;
				font-weight: $font-medium;
				color: $neutral-600;
			}
		}

		&__check {
			display: flex;
			align-items: center;
			gap: $space-2;
			font-size: $text-sm;
			color: $neutral-800;
			cursor: pointer;

			input { accent-color: $primary-600; }
			span { min-width: 0; overflow-wrap: anywhere; }
		}

		&__note {
			margin: 0;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__problem {
			margin: 0;
			font-size: $text-xs;
			color: $error-700;
		}
	}
</style>
