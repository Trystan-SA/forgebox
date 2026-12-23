<script lang="ts">
	interface Props {
		name: string;
		unsaved: boolean;
		saving: boolean;
		savable: boolean;
		hint: string;
		menuOpen: boolean;
		onsave: () => void;
		ondiscard: () => void;
		onmore: (event: MouseEvent) => void;
	}

	let {
		name = $bindable(),
		unsaved,
		saving,
		savable,
		hint,
		menuOpen,
		onsave,
		ondiscard,
		onmore
	}: Props = $props();
</script>

<div class="toolbar">
	<input
		class="toolbar__name"
		aria-label="Factory name"
		aria-invalid={name.trim() === ''}
		placeholder="Factory name"
		autocomplete="off"
		spellcheck="false"
		bind:value={name}
	/>
	{#if unsaved}
		<span class="toolbar__divider" aria-hidden="true"></span>
		<span class="toolbar__state" role="status">
			<span class="toolbar__dot" aria-hidden="true"></span>
			<span class="toolbar__words">Unsaved changes</span>
		</span>
		<button
			type="button"
			class="btn-ghost toolbar__button"
			title="Go back to the saved factory"
			disabled={saving}
			onclick={ondiscard}
		>
			Discard
		</button>
		<button type="button" class="btn-primary toolbar__button" title={hint} disabled={!savable} onclick={onsave}>
			{saving ? 'Saving' : 'Save'}
		</button>
	{/if}
	<span class="toolbar__divider" aria-hidden="true"></span>
	<button
		type="button"
		class="toolbar__more"
		aria-label="More"
		title="More actions"
		aria-haspopup="menu"
		aria-expanded={menuOpen}
		onclick={onmore}
	>
		<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
			<circle cx="5" cy="12" r="1.75" /><circle cx="12" cy="12" r="1.75" /><circle cx="19" cy="12" r="1.75" />
		</svg>
	</button>
</div>

<style lang="scss">
	.toolbar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: $space-1;
		padding: $space-1;
		background: $neutral-0;
		border: 1px solid $neutral-200;
		border-radius: $radius-xl;
		box-shadow: $shadow-md;

		&__name {
			field-sizing: content;
			flex: 0 1 auto;
			min-width: 6rem;
			max-width: min(18rem, 100%);
			height: 2rem;
			padding: 0 $space-3;
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
			text-overflow: ellipsis;
			background: transparent;
			border: 1px solid transparent;
			border-radius: $radius-lg;
			transition: border-color $transition-fast, background $transition-fast;

			&:hover {
				background: $neutral-50;
				border-color: $neutral-300;
			}

			&:focus {
				outline: none;
				background: $neutral-0;
				border-color: $primary-500;
				box-shadow: 0 0 0 1px $primary-500;
			}

			&[aria-invalid='true'] { border-color: $error-500; }
		}

		&__divider {
			flex: 0 0 1px;
			height: 1.25rem;
			margin: 0 $space-1;
			background: $neutral-200;
		}

		&__state {
			display: inline-flex;
			flex: 0 0 auto;
			align-items: center;
			gap: $space-2;
			padding: 0 $space-2 0 $space-1;
			font-size: $text-xs;
			font-weight: $font-medium;
			color: $neutral-600;
			white-space: nowrap;
		}

		&__dot {
			width: 0.5rem;
			height: 0.5rem;
			background: $warning-500;
			border-radius: $radius-full;
		}

		&__words {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);

			@include sm {
				position: static;
				width: auto;
				height: auto;
				clip-path: none;
			}
		}

		&__button {
			flex: 0 0 auto;
			height: 2rem;
			padding: 0 $space-3;

			&:disabled {
				pointer-events: auto;
				cursor: not-allowed;
			}

			&.btn-primary:disabled:hover { background: $primary-600; }
			&.btn-ghost:disabled:hover { background: transparent; }
		}

		&__more {
			display: inline-flex;
			flex: 0 0 auto;
			align-items: center;
			justify-content: center;
			width: 2rem;
			height: 2rem;
			padding: 0;
			color: $neutral-500;
			background: transparent;
			border: none;
			border-radius: $radius-lg;
			cursor: pointer;

			svg {
				width: 1rem;
				height: 1rem;
			}

			&:hover,
			&[aria-expanded='true'] {
				color: $neutral-900;
				background: $neutral-100;
			}

			&:focus-visible { outline: 2px solid $primary-500; }
		}
	}
</style>
