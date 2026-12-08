<script lang="ts">
	import { tick } from 'svelte';
	import { renderMarkdown } from '#lib/utils/markdown';

	interface Props {
		value: string;
		id: string;
		label: string;
		rows?: number;
		invalid?: boolean;
		describedby?: string;
		placeholder?: string;
		onchange: (value: string) => void;
	}

	let {
		value,
		id,
		label,
		rows = 6,
		invalid = false,
		describedby,
		placeholder,
		onchange
	}: Props = $props();

	let open = $state(false);
	let preview = $state(false);
	let trigger = $state<HTMLButtonElement | null>(null);
	let big = $state<HTMLTextAreaElement | null>(null);

	const html = $derived(preview ? renderMarkdown(value) : '');

	async function expand() {
		preview = false;
		open = true;
		await tick();
		big?.focus();
	}

	function collapse() {
		open = false;
		trigger?.focus();
	}

	function keydown(event: KeyboardEvent) {
		if (event.key !== 'Escape') return;
		event.preventDefault();
		event.stopPropagation();
		collapse();
	}
</script>

<div class="mdf">
	<div class="mdf__bar">
		<label class="mdf__label" for={id}>{label}</label>
		<button
			type="button"
			class="mdf__expand"
			aria-label="Open {label} full size"
			title="Full size"
			bind:this={trigger}
			onclick={expand}
		>
			<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
				<path d="M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7" />
			</svg>
		</button>
	</div>
	<textarea
		{id}
		class="mdf__input"
		{rows}
		{placeholder}
		spellcheck="true"
		aria-invalid={invalid ? 'true' : undefined}
		aria-describedby={describedby}
		{value}
		oninput={(event) => onchange(event.currentTarget.value)}
	></textarea>
</div>

{#if open}
	<button type="button" class="mdf__overlay" aria-label="Close full size editor" onclick={collapse}></button>
	<div class="mdf__drawer" role="dialog" aria-modal="true" aria-label={label} tabindex="-1" onkeydown={keydown}>
		<header class="mdf__head">
			<h3 class="mdf__title">{label}</h3>
			<div class="mdf__modes" role="group" aria-label="View">
				<button type="button" class="mdf__mode" aria-pressed={!preview} onclick={() => (preview = false)}>Edit</button>
				<button type="button" class="mdf__mode" aria-pressed={preview} onclick={() => (preview = true)}>Preview</button>
			</div>
			<button type="button" class="mdf__expand" aria-label="Close full size editor" title="Close" onclick={collapse}>
				<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
					<path d="M4 14h6v6M20 10h-6V4M14 10l7-7M3 21l7-7" />
				</svg>
			</button>
		</header>
		{#if preview}
			<div class="mdf__preview">
				{#if value.trim() === ''}
					<p class="mdf__empty">Nothing to preview.</p>
				{:else}
					{@html html}
				{/if}
			</div>
		{:else}
			<textarea
				class="mdf__big"
				aria-label={label}
				spellcheck="true"
				{placeholder}
				bind:this={big}
				{value}
				oninput={(event) => onchange(event.currentTarget.value)}
			></textarea>
		{/if}
	</div>
{/if}

<style lang="scss">
	.mdf {
		display: flex;
		flex-direction: column;
		gap: $space-1;

		&__bar {
			display: flex;
			align-items: center;
			justify-content: space-between;
		}

		&__label {
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-700;
		}

		&__expand {
			@include flex-center;
			width: 1.75rem;
			height: 1.75rem;
			padding: 0;
			color: $neutral-500;
			background: transparent;
			border: 0;
			border-radius: $radius-lg;
			cursor: pointer;

			svg { width: 1rem; height: 1rem; }

			&:hover { color: $neutral-900; background: $neutral-100; }

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 1px;
			}
		}

		&__input {
			@include input-base;
			resize: vertical;
			font-family: $font-mono;
			font-size: $text-sm;

			&[aria-invalid='true'] { border-color: $error-600; }
		}

		&__overlay {
			position: fixed;
			inset: 0;
			z-index: 60;
			background: rgba($neutral-900, 0.4);
			border: 0;
			cursor: default;
			animation: mdf-fade 0.15s ease-out;
		}

		&__drawer {
			position: fixed;
			top: 0;
			right: 0;
			bottom: 0;
			z-index: 61;
			display: flex;
			flex-direction: column;
			gap: $space-3;
			width: min(52rem, 100vw);
			padding: $space-4 $space-6 $space-6;
			background: $neutral-0;
			border-left: 1px solid $neutral-200;
			box-shadow: $shadow-lg;
			animation: mdf-slide 0.2s cubic-bezier(0.16, 1, 0.3, 1);

			@media (prefers-reduced-motion: reduce) { animation: none; }
		}

		&__head {
			display: flex;
			align-items: center;
			gap: $space-3;
		}

		&__title {
			flex: 1;
			min-width: 0;
			font-size: $text-lg;
			font-weight: $font-semibold;
			color: $neutral-900;
		}

		&__modes {
			display: inline-flex;
			padding: 2px;
			background: $neutral-100;
			border-radius: $radius-lg;
		}

		&__mode {
			padding: $space-1 $space-3;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-600;
			background: transparent;
			border: 0;
			border-radius: $radius-md;
			cursor: pointer;

			&[aria-pressed='true'] {
				color: $neutral-900;
				background: $neutral-0;
				box-shadow: $shadow-sm;
			}

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 1px;
			}
		}

		&__big {
			@include input-base;
			flex: 1;
			min-height: 0;
			resize: none;
			font-family: $font-mono;
			font-size: $text-sm;
			line-height: $leading-relaxed;
		}

		&__preview {
			flex: 1;
			min-height: 0;
			padding: $space-3 $space-4;
			overflow-y: auto;
			font-size: $text-sm;
			line-height: $leading-relaxed;
			color: $neutral-800;
			border: 1px solid $neutral-200;
			border-radius: $radius-lg;
			@include scrollbar-thin;

			:global(h1), :global(h2), :global(h3), :global(h4) {
				margin: $space-4 0 $space-2;
				font-weight: $font-semibold;
				color: $neutral-900;
			}
			:global(h1) { font-size: $text-lg; }
			:global(h2), :global(h3), :global(h4) { font-size: $text-base; }
			:global(p), :global(ul), :global(ol), :global(blockquote), :global(pre) { margin: 0 0 $space-3; }
			:global(ul), :global(ol) { padding-left: $space-6; }
			:global(blockquote) {
				padding-left: $space-3;
				color: $neutral-600;
				border-left: 3px solid $neutral-200;
			}
			:global(code) {
				font-family: $font-mono;
				font-size: $text-xs;
				padding: 1px $space-1;
				background: $neutral-100;
				border-radius: $radius-md;
			}
			:global(pre) {
				padding: $space-3;
				overflow-x: auto;
				background: $neutral-50;
				border: 1px solid $neutral-200;
				border-radius: $radius-lg;
			}
			:global(pre code) { padding: 0; background: transparent; }
			:global(a) { color: $primary-700; }
		}

		&__empty {
			margin: 0;
			color: $neutral-500;
		}
	}

	@keyframes mdf-fade {
		from { opacity: 0; }
		to { opacity: 1; }
	}

	@keyframes mdf-slide {
		from { transform: translateX(100%); }
		to { transform: translateX(0); }
	}
</style>
