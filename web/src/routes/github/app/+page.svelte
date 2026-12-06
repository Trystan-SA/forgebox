<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { connectGitHub } from '#lib/api/client';
	import { STATE_KEY, returned } from '#lib/work/github';
	import { failureMessage } from '#lib/work/errors';

	let error = $state<string | null>(null);

	onMount(async () => {
		const expected = sessionStorage.getItem(STATE_KEY);
		sessionStorage.removeItem(STATE_KEY);
		const code = returned(
			page.url.searchParams.get('code'),
			page.url.searchParams.get('state'),
			expected
		);
		if (!code) {
			error = 'This connection was not started in this tab. Start again.';
			return;
		}
		try {
			const app = await connectGitHub(code);
			window.location.assign(app.install_url);
		} catch (err) {
			error = failureMessage('GitHub not connected', err);
		}
	});
</script>

<main class="github">
	{#if error}
		<div class="github__failed">
			<p>{error}</p>
			<a href="/settings?tab=projects" class="btn-primary">Add project</a>
		</div>
	{:else}
		<p>Connecting</p>
	{/if}
</main>

<style lang="scss">
	.github {
		@include flex-center;
		min-height: 100vh;
		padding: $space-6;
		font-size: $text-sm;
		color: $neutral-500;
		background: $neutral-50;

		&__failed {
			@include card;
			display: flex;
			flex-direction: column;
			align-items: flex-start;
			gap: $space-4;
			max-width: 28rem;
			padding: $space-8;
			color: $error-700;
		}
	}
</style>
