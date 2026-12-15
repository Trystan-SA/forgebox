<script lang="ts">
	import '#lib/styles/global.scss';
	import { isAuthenticated } from '#lib/stores/auth';
	import { checkSetupStatus } from '#lib/api/client';
	import { failureMessage } from '#lib/work/errors';
	import LoadError from '#lib/components/LoadError.svelte';
	import { goto } from '$app/navigation';
	import { HOME_PATH } from '#lib/work/nav';
	import { page } from '$app/state';
	import { onMount } from 'svelte';
	import type { Snippet } from 'svelte';

	interface Props {
		children: Snippet;
	}

	let { children }: Props = $props();
	let ready = $state(false);
	let setupError = $state<string | null>(null);
	let checking = $state(false);

	const publicPaths = ['/login', '/setup'];

	async function checkSetup() {
		checking = true;
		try {
			const res = await checkSetupStatus();
			setupError = null;
			if (res.setup_required) {
				await goto('/setup');
			}
		} catch (err) {
			setupError = failureMessage('Setup not checked', err);
		} finally {
			checking = false;
		}
	}

	onMount(async () => {
		if (!$isAuthenticated) await checkSetup();
		ready = true;
	});

	$effect(() => {
		if (!ready) return;

		const path = page.url.pathname;

		if (!$isAuthenticated && !publicPaths.includes(path)) {
			goto('/login');
		} else if ($isAuthenticated && (path === '/' || path === '/login' || path === '/setup')) {
			goto(HOME_PATH);
		}
	});
</script>

{#if setupError && !$isAuthenticated}
	<div class="setup-check">
		<LoadError message={setupError} busy={checking} onaction={checkSetup} />
	</div>
{/if}

{#if ready && ($isAuthenticated || publicPaths.includes(page.url.pathname))}
	{@render children()}
{/if}

<style lang="scss">
	.setup-check {
		position: fixed;
		top: $space-4;
		left: 50%;
		z-index: 100;
		width: calc(100% - #{$space-8});
		max-width: 32rem;
		transform: translateX(-50%);
		box-shadow: $shadow-lg;
		border-radius: $radius-lg;
	}
</style>
