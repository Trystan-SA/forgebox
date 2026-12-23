<script lang="ts">
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { currentUser, userRole } from '#lib/stores/auth';
	import { signOut } from '#lib/stores/session';
	import { GITHUB_NOT_LOADED, githubStore, refreshGitHub } from '#lib/stores/github.svelte';
	import { githubNotice } from '#lib/work/githubStatus';
	import { CLAUDE_NOT_CHECKED, claudeDialog, claudeStore, refreshClaude } from '#lib/stores/claude.svelte';
	import { CLAUDE_EVERY, claudeNotice, usesClaude } from '#lib/work/claude';
	import { poll } from '#lib/work/live';
	import { factoryStore } from '#lib/stores/factories.svelte';
	import { accountName } from '#lib/work/account';
	import { PROVIDERS_NOT_LOADED, providersStore, refreshProviders } from '#lib/stores/providers.svelte';
	import { socketStore } from '#lib/stores/socket.svelte';
	import { connectionLabel } from '#lib/stores/connection';
	import { closeTarget } from '#lib/work/settingsReturn';
	import { version } from '../../../package.json';

	let accountOpen = $state(false);
	let account = $state<HTMLElement | null>(null);

	function outside(event: MouseEvent) {
		if (accountOpen && account && !account.contains(event.target as Node)) accountOpen = false;
	}

	function escape(event: KeyboardEvent) {
		if (event.key === 'Escape') accountOpen = false;
	}

	const settingsOpen = $derived(page.url.pathname.startsWith('/settings'));

	function toggleSettings(event: MouseEvent) {
		if (!settingsOpen) return;
		event.preventDefault();
		goto(closeTarget());
	}

	const notice = $derived(
		githubNotice($userRole, {
			loaded: githubStore.loaded,
			error: githubStore.error,
			connections: githubStore.connections.length
		})
	);

	const needsClaude = $derived(usesClaude(factoryStore.factories));
	const claude = $derived(claudeNotice(needsClaude, claudeStore));

	$effect(() => {
		if (!needsClaude) return;
		untrack(() => void refreshClaude());
		return poll({ every: CLAUDE_EVERY, load: refreshClaude, onFailure: () => {} });
	});

	const hasProviders = $derived(!providersStore.loaded || providersStore.providers.length > 0);
</script>

<svelte:window onclick={outside} onkeydown={escape} />

<footer class="statusbar">
	<a href="/settings" class="statusbar__settings" onclick={toggleSettings} aria-label={hasProviders ? 'Settings' : 'Settings — no providers configured'} title={hasProviders ? 'Settings' : 'No providers configured'}>
		<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M10.325 4.317c.426-1.756 2.924-1.756 3.35 0a1.724 1.724 0 002.573 1.066c1.543-.94 3.31.826 2.37 2.37a1.724 1.724 0 001.066 2.573c1.756.426 1.756 2.924 0 3.35a1.724 1.724 0 00-1.066 2.573c.94 1.543-.826 3.31-2.37 2.37a1.724 1.724 0 00-2.573 1.066c-.426 1.756-2.924 1.756-3.35 0a1.724 1.724 0 00-2.573-1.066c-1.543.94-3.31-.826-2.37-2.37a1.724 1.724 0 00-1.066-2.573c-1.756-.426-1.756-2.924 0-3.35a1.724 1.724 0 001.066-2.573c-.94-1.543.826-3.31 2.37-2.37.996.608 2.296.07 2.572-1.065z" /><path d="M15 12a3 3 0 11-6 0 3 3 0 016 0z" /></svg>
		{#if !hasProviders}
			<span class="statusbar__warn" aria-hidden="true"></span>
		{/if}
	</a>
	{#if $currentUser}
		<div
			class="statusbar__account"
			bind:this={account}
			role="presentation"
			onmouseenter={() => (accountOpen = true)}
			onmouseleave={() => (accountOpen = false)}
			onfocusin={() => (accountOpen = true)}
			onfocusout={(event) => {
				if (!account?.contains(event.relatedTarget as Node | null)) accountOpen = false;
			}}
		>
			<button
				class="statusbar__account-name"
				type="button"
				aria-haspopup="true"
				aria-expanded={accountOpen}
				onclick={() => (accountOpen = true)}
			>
				{accountName($currentUser)}
			</button>
			{#if accountOpen}
				<div class="statusbar__popup" role="group" aria-label="Account">
					<span class="statusbar__popup-name">{accountName($currentUser)}</span>
					<span class="statusbar__popup-email">{$currentUser.email}</span>
					<span class="statusbar__popup-role">{$currentUser.role}</span>
					<button class="btn-secondary statusbar__signout" type="button" onclick={signOut}>Sign out</button>
				</div>
			{/if}
		</div>
	{/if}
	<span class="statusbar__state">
		{#if providersStore.error}
			<span class="statusbar__problem" role="alert">
				<span class="statusbar__problem-text" title={providersStore.error}>{PROVIDERS_NOT_LOADED}</span>
				<button
					type="button"
					class="statusbar__retry"
					disabled={providersStore.loading}
					onclick={() => refreshProviders()}
				>
					Retry
				</button>
			</span>
		{/if}
		{#if notice === 'not-loaded'}
			<span class="statusbar__problem" role="alert">
				<span class="statusbar__problem-text" title={githubStore.error}>{GITHUB_NOT_LOADED}</span>
				<button type="button" class="statusbar__retry" disabled={githubStore.loading} onclick={() => refreshGitHub()}>
					Retry
				</button>
			</span>
		{:else if notice === 'connect'}
			<span class="statusbar__problem" role="status">
				<span class="statusbar__problem-text">GitHub not connected</span>
				<a class="statusbar__retry" href="/settings?tab=github">Connect</a>
			</span>
		{/if}
		{#if claude === 'not-checked'}
			<span class="statusbar__problem" role="alert">
				<span class="statusbar__problem-text" title={claudeStore.error}>{CLAUDE_NOT_CHECKED}</span>
				<button type="button" class="statusbar__retry" disabled={claudeStore.loading} onclick={() => refreshClaude()}>
					Retry
				</button>
			</span>
		{:else if claude === 'connect'}
			<span class="statusbar__problem" role="status">
				<span class="statusbar__problem-text">Claude not connected</span>
				<button type="button" class="statusbar__retry" onclick={() => (claudeDialog.open = true)}>Connect</button>
			</span>
		{/if}
		<span class="statusbar__pulse" class:statusbar__pulse--off={!socketStore.connected}></span>
		<span class="statusbar__connection" role="status">{connectionLabel(socketStore.connected, socketStore.problem)}</span>
		<span class="statusbar__version">v{version}</span>
	</span>
</footer>

<style lang="scss">
	.statusbar {
		display: flex;
		align-items: center;
		gap: $space-2;
		height: $statusbar-height;
		padding: 0 $space-4;
		flex-shrink: 0;
		background: $ink-900;
		border-top: 1px solid rgba(255, 255, 255, 0.07);
		font-size: $text-xs;
		color: $ink-400;

		&__pulse {
			width: 7px;
			height: 7px;
			border-radius: 50%;
			background: $success-500;
			box-shadow: 0 0 0 2px color-mix(in srgb, #{$success-500} 20%, transparent);

			&--off {
				background: $error-500;
				box-shadow: 0 0 0 2px color-mix(in srgb, #{$error-500} 20%, transparent);
			}
		}

		&__warn {
			position: absolute;
			top: 2px;
			right: 2px;
			width: 8px;
			height: 8px;
			border-radius: 50%;
			background: $warning-500;
			box-shadow: 0 0 0 2px $ink-900;
		}

		&__account {
			position: relative;
			display: flex;
			align-items: center;
			height: 100%;
			min-width: 0;
		}

		&__account-name {
			border: none;
			background: transparent;
			padding: 0 $space-1;
			font: inherit;
			color: $ink-100;
			font-weight: $font-medium;
			cursor: default;
			@include truncate;
		}

		&__popup {
			display: flex;
			position: absolute;
			left: 0;
			bottom: 100%;
			min-width: 14rem;
			flex-direction: column;
			gap: 2px;
			padding: $space-3;
			background: $ink-800;
			border: 1px solid rgba(255, 255, 255, 0.1);
			border-radius: $radius-lg;
			box-shadow: 0 4px 16px rgba(0, 0, 0, 0.35);
			z-index: 200;
		}

		&__popup-name {
			color: $ink-100;
			font-weight: $font-semibold;
		}

		&__popup-email {
			font-family: $font-mono;
			font-size: 10px;
			@include truncate;
		}

		&__popup-role {
			text-transform: capitalize;
			opacity: 0.7;
			margin-bottom: $space-2;
		}

		&__signout {
			width: 100%;
		}

		&__state {
			display: flex;
			align-items: center;
			gap: $space-2;
			margin-left: auto;
			min-width: 0;
		}

		&__problem {
			display: flex;
			align-items: center;
			gap: $space-2;
			min-width: 0;
			margin-right: $space-3;
			color: $error-500;
		}

		&__problem-text {
			@include truncate;
		}

		&__connection {
			white-space: nowrap;
		}

		&__retry {
			flex-shrink: 0;
			text-decoration: none;
			padding: 2px $space-2;
			font: inherit;
			font-weight: $font-medium;
			color: $ink-100;
			background: rgba(255, 255, 255, 0.08);
			border: 1px solid rgba(255, 255, 255, 0.12);
			border-radius: $radius-md;
			cursor: pointer;
			transition: background $transition-fast;

			&:hover:not(:disabled) {
				background: rgba(255, 255, 255, 0.14);
			}

			&:focus-visible {
				outline: 2px solid $primary-500;
				outline-offset: 1px;
			}

			&:disabled {
				opacity: 0.5;
				cursor: not-allowed;
			}
		}

		&__version {
			font-family: $font-mono;
			font-size: 10px;
			opacity: 0.6;
		}

		&__settings {
			position: relative;
			@include flex-center;
			width: 30px;
			height: 30px;
			border-radius: $radius-md;
			color: $ink-400;
			transition: color $transition-fast, background $transition-fast;

			&:hover {
				color: $ink-100;
				background: rgba(255, 255, 255, 0.06);
			}
		}
	}
</style>
