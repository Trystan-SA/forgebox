<script lang="ts">
	import type { Snippet } from 'svelte';
	import { page } from '$app/state';
	import { HOME_PATH } from '#lib/work/nav';

	interface NavItem {
		name: string;
		href: string;
		icon: string;
		active?: boolean;
		children?: NavItem[];
		add?: { label: string; placeholder: string; onadd: (name: string) => Promise<boolean> };
		warning?: boolean;
		warningLabel?: string;
	}

	interface NavGroup {
		label: string;
		items: NavItem[];
	}

	interface Props {
		groups: NavGroup[];
		title?: string;
		collapsed?: boolean;
		brand?: boolean;
		header?: Snippet;
	}

	let { groups, title = 'ForgeBox', collapsed = $bindable(false), brand = true, header }: Props = $props();

	function isActive(href: string, exact = false): boolean {
		if (exact) return page.url.pathname === href;
		return page.url.pathname === href ||
			(href !== '/' && page.url.pathname.startsWith(href));
	}

	let adding = $state<string | null>(null);
	let newName = $state('');
	let adder = $state(false);
	let nameInput = $state<HTMLInputElement | null>(null);

	$effect(() => {
		if (adding && nameInput) nameInput.focus();
	});

	function beginAdd(item: NavItem) {
		adding = item.name;
		newName = '';
	}

	function stopAdd() {
		adding = null;
		newName = '';
	}

	async function submitAdd(event: SubmitEvent, item: NavItem) {
		event.preventDefault();
		const name = newName.trim();
		if (!name || !item.add || adder) return;
		adder = true;
		try {
			if (await item.add.onadd(name)) stopAdd();
		} finally {
			adder = false;
		}
	}

	function isExpanded(item: NavItem): boolean {
		if (!item.children) return false;
		return isActive(item.href) || item.children.some((c) => isActive(c.href));
	}

</script>

<aside class="sb" class:sb--c={collapsed}>
	<div class="sb__head" class:sb__head--bare={!brand}>
		{#if brand}
		<a href={HOME_PATH} class="sb__brand">
			<div class="sb__logo">
				<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
					<path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z" />
				</svg>
			</div>
			{#if !collapsed}
				<span class="sb__brand-name">{title}</span>
			{/if}
		</a>
		{/if}
		{#if header && !collapsed}
			<div class="sb__header">{@render header()}</div>
		{/if}
		<button class="sb__toggle" onclick={() => { collapsed = !collapsed; }} aria-label={collapsed ? 'Expand sidebar' : 'Collapse sidebar'}>
			<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
				{#if collapsed}
					<polyline points="9 18 15 12 9 6" />
				{:else}
					<polyline points="15 18 9 12 15 6" />
				{/if}
			</svg>
		</button>
	</div>

	<nav class="sb__nav">
		{#each groups as group}
			<div class="sb__group">
				{#if !collapsed}
					<span class="sb__group-label">{group.label}</span>
				{:else}
					<span class="sb__divider"></span>
				{/if}
				{#each group.items as item}
					<div class="sb__row">
					<a
						href={item.href}
						class="sb__link"
						class:sb__link--active={isActive(item.href) && !item.children}
						class:sb__link--parent={isExpanded(item)}
					>
						<span class="sb__link-icon">
							<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d={item.icon} /></svg>
							{#if item.warning && collapsed}
								<span class="sb__warn-dot" aria-hidden="true"></span>
							{/if}
						</span>
						{#if !collapsed}
							<span class="sb__link-name">{item.name}</span>
							{#if item.warning}
								<span class="sb__warn" title={item.warningLabel ?? `${item.name} needs attention`} aria-label={item.warningLabel ?? `${item.name} needs attention`}>
									<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z" /><line x1="12" y1="9" x2="12" y2="13" /><line x1="12" y1="17" x2="12.01" y2="17" /></svg>
								</span>
							{/if}
							{#if item.children}
								<svg class="sb__chevron" class:sb__chevron--open={isExpanded(item)} width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5"><polyline points="9 18 15 12 9 6" /></svg>
							{/if}
						{/if}
						{#if collapsed}
							<span class="sb__tip">{item.warning ? `${item.name} — ${item.warningLabel ?? 'needs attention'}` : item.name}</span>
						{/if}
					</a>
					{#if item.add && !collapsed}
						<button
							type="button"
							class="sb__add"
							aria-label={item.add.label}
							title={item.add.label}
							onclick={() => beginAdd(item)}
						>
							<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>
						</button>
					{/if}
					</div>
					{#if !collapsed && ((item.children && isExpanded(item)) || adding === item.name)}
						<div class="sb__sub">
							{#each item.children ?? [] as child}
								<a href={child.href} class="sb__sub-link" class:sb__sub-link--active={child.active ?? isActive(child.href, true)}>
									<span class="sb__sub-dot"></span>
									<span>{child.name}</span>
								</a>
							{/each}
							{#if item.add && adding === item.name}
								<form class="sb__new" onsubmit={(event) => submitAdd(event, item)}>
									<label class="sb__new-label" for="sb-new-{item.name}">{item.add.label}</label>
									<input
										id="sb-new-{item.name}"
										class="sb__new-input"
										placeholder={item.add.placeholder}
										autocomplete="off"
										disabled={adder}
										bind:this={nameInput}
										bind:value={newName}
										onkeydown={(event) => event.key === 'Escape' && stopAdd()}
										onblur={() => newName.trim() === '' && !adder && stopAdd()}
									/>
									<button
										type="submit"
										class="sb__new-send"
										aria-label="Create"
										disabled={newName.trim() === '' || adder}
									>
										<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7.5" /></svg>
									</button>
								</form>
							{/if}
						</div>
					{/if}
				{/each}
			</div>
		{/each}
	</nav>

</aside>

<style lang="scss">
	$sb-expanded: $sidebar-width;
	$sb-collapsed: 52px;
	$sb-bg: $ink-900;
	$sb-hover: rgba(255, 255, 255, 0.06);
	$sb-active: color-mix(in srgb, #{$primary-400} 12%, transparent);
	$sb-border: rgba(255, 255, 255, 0.07);
	$sb-text: $ink-400;
	$sb-bright: $ink-100;
	$sb-accent: $primary-400;
	$sb-ease: cubic-bezier(0.4, 0, 0.2, 1);

	.sb {
		display: flex;
		flex-direction: column;
		width: $sb-expanded;
		height: 100%;
		background: $sb-bg;
		border-right: 1px solid $sb-border;
		overflow: hidden;
		transition: width 0.22s $sb-ease;
		flex-shrink: 0;

		&--c {
			width: $sb-collapsed;
		}

		&__head {
			display: flex;
			align-items: center;
			height: $topbar-height;
			padding: 0 $space-2;
			flex-shrink: 0;
			border-bottom: 1px solid $sb-border;
			gap: $space-1;

			&--bare { justify-content: flex-end; }

			.sb--c & {
				flex-direction: column;
				height: auto;
				padding: $space-2;
				gap: $space-2;
			}
		}

		&__header {
			flex: 1;
			min-width: 0;
		}

		&__brand {
			display: flex;
			align-items: center;
			gap: $space-2;
			color: $sb-bright;
			text-decoration: none;
			flex: 1;
			min-width: 0;
			padding: 0 $space-1;

			.sb--c & {
				flex: 0;
				padding: 0;
			}
		}

		&__logo {
			@include flex-center;
			width: 32px;
			height: 32px;
			flex-shrink: 0;
			color: $sb-accent;
		}

		&__brand-name {
			font-size: $text-sm;
			font-weight: $font-bold;
			letter-spacing: 0.03em;
			white-space: nowrap;
			@include truncate;
		}

		&__toggle {
			@include flex-center;
			width: 28px;
			height: 28px;
			flex-shrink: 0;
			border: none;
			background: transparent;
			border-radius: $radius-md;
			color: $sb-text;
			cursor: pointer;
			transition: color $transition-fast, background $transition-fast;

			&:hover {
				background: $sb-hover;
				color: $sb-bright;
			}

			.sb--c & {
				width: 36px;
				height: 28px;
				border: 1px solid $sb-border;
				border-radius: $radius-lg;

				&:hover {
					border-color: rgba(255, 255, 255, 0.15);
				}
			}
		}

		&__nav {
			flex: 1;
			padding: $space-2;
			display: flex;
			flex-direction: column;
			gap: $space-3;
			overflow-y: auto;
			scrollbar-width: thin;
			scrollbar-color: rgba(255, 255, 255, 0.08) transparent;
		}

		&__group {
			display: flex;
			flex-direction: column;
			gap: 1px;
		}

		&__group-label {
			font-family: $font-mono;
			font-size: 10px;
			font-weight: $font-semibold;
			text-transform: uppercase;
			letter-spacing: 0.08em;
			color: $sb-text;
			opacity: 0.45;
			padding: $space-1 $space-2;
			margin-bottom: 2px;
			white-space: nowrap;
		}

		&__divider {
			display: block;
			height: 1px;
			background: $sb-border;
			margin: $space-1 $space-2;
		}

		&__row {
			position: relative;
		}

		&__add {
			position: absolute;
			top: 50%;
			right: 1.75rem;
			display: inline-flex;
			align-items: center;
			justify-content: center;
			width: 1.5rem;
			height: 1.5rem;
			padding: 0;
			color: $sb-text;
			background: transparent;
			border: none;
			border-radius: $radius-md;
			cursor: pointer;
			transform: translateY(-50%);
			transition: color $transition-fast, background $transition-fast;

			&:hover {
				color: #fff;
				background: rgba(255, 255, 255, 0.1);
			}

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 1px;
			}
		}

		&__new {
			display: flex;
			align-items: stretch;
			padding: 2px 0 2px $space-2;
		}

		&__new-send {
			display: inline-flex;
			align-items: center;
			justify-content: center;
			flex: 0 0 auto;
			width: 1.75rem;
			padding: 0;
			color: #fff;
			background: $solid-primary-600;
			border: 1px solid $primary-600;
			border-radius: 0 $radius-md $radius-md 0;
			cursor: pointer;

			&:hover:not(:disabled) { background: $primary-500; }

			&:focus-visible {
				outline: 2px solid $primary-300;
				outline-offset: 1px;
			}

			&:disabled {
				opacity: 0.4;
				cursor: not-allowed;
			}
		}

		&__new-label {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
			white-space: nowrap;
		}

		&__new-input {
			flex: 1 1 auto;
			min-width: 0;
			padding: 4px $space-2;
			font-size: $text-xs;
			color: #fff;
			background: rgba(255, 255, 255, 0.08);
			border: 1px solid rgba(255, 255, 255, 0.2);
			border-right: none;
			border-radius: $radius-md 0 0 $radius-md;

			&::placeholder { color: rgba(255, 255, 255, 0.4); }

			&:focus {
				outline: none;
				border-color: $primary-400;
			}
		}

		&__link {
			position: relative;
			display: flex;
			align-items: center;
			gap: $space-2;
			padding: 7px $space-2;
			border-radius: $radius-lg;
			color: $sb-text;
			text-decoration: none;
			font-size: $text-sm;
			font-weight: $font-medium;
			white-space: nowrap;
			transition: color $transition-fast, background $transition-fast;

			.sb--c & {
				justify-content: center;
				padding: 8px;
			}

			&:hover {
				background: $sb-hover;
				color: $sb-bright;
			}

			&--active {
				background: $sb-active;
				color: $sb-accent;
			}

			&--parent {
				color: $sb-bright;
			}
		}

		&__link-icon {
			@include flex-center;
			position: relative;
			width: 20px;
			height: 20px;
			flex-shrink: 0;

			svg { display: block; }
		}

		&__warn {
			@include flex-center;
			flex-shrink: 0;
			color: $warning-500;
			margin-left: auto;

			svg {
				display: block;
				filter: drop-shadow(0 0 4px color-mix(in srgb, #{$warning-500} 45%, transparent));
			}
		}

		&__warn-dot {
			position: absolute;
			top: -2px;
			right: -2px;
			width: 8px;
			height: 8px;
			border-radius: 50%;
			background: $warning-500;
			box-shadow: 0 0 0 2px $sb-bg, 0 0 6px color-mix(in srgb, #{$warning-500} 60%, transparent);
		}

		&__link-name {
			flex: 1;
			min-width: 0;
			@include truncate;
		}

		&__chevron {
			flex-shrink: 0;
			color: $sb-text;
			opacity: 0.4;
			transition: transform $transition-fast;

			&--open { transform: rotate(90deg); }
		}

		&__tip {
			position: absolute;
			left: calc(100% + 10px);
			top: 50%;
			transform: translateY(-50%);
			background: $ink-800;
			color: $sb-bright;
			font-size: $text-xs;
			font-weight: $font-medium;
			padding: 4px 10px;
			border-radius: $radius-md;
			white-space: nowrap;
			opacity: 0;
			pointer-events: none;
			transition: opacity 0.12s ease;
			z-index: 200;
			box-shadow: 0 2px 8px rgba(0, 0, 0, 0.3);

			&::before {
				content: '';
				position: absolute;
				right: 100%;
				top: 50%;
				transform: translateY(-50%);
				border: 4px solid transparent;
				border-right-color: $ink-800;
			}

			.sb__link:hover & {
				opacity: 1;
			}
		}

		&__sub {
			display: flex;
			flex-direction: column;
			padding-left: 30px;
			margin: 2px 0 $space-1;
			position: relative;

			&::before {
				content: '';
				position: absolute;
				left: 19px;
				top: 0;
				bottom: 4px;
				width: 1px;
				background: $sb-border;
			}
		}

		&__sub-link {
			display: flex;
			align-items: center;
			gap: $space-2;
			padding: 5px $space-2;
			border-radius: $radius-md;
			color: $sb-text;
			text-decoration: none;
			font-size: $text-xs;
			font-weight: $font-medium;
			white-space: nowrap;
			transition: color $transition-fast, background $transition-fast;

			&:hover {
				color: $sb-bright;
				background: $sb-hover;
			}

			&--active {
				color: $sb-accent;

				.sb__sub-dot {
					background: $sb-accent;
					box-shadow: 0 0 0 2px color-mix(in srgb, #{$primary-400} 20%, transparent);
				}
			}
		}

		&__sub-dot {
			width: 5px;
			height: 5px;
			border-radius: 50%;
			background: rgba(255, 255, 255, 0.15);
			flex-shrink: 0;
			transition: all $transition-fast;
		}
	}
</style>
