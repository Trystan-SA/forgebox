<script lang="ts">
	import type { Snippet } from 'svelte';
	import Crate from '#lib/components/Crate.svelte';
	import Logo from '#lib/components/Logo.svelte';
	import { currentUser } from '#lib/stores/auth';
	import { signOut } from '#lib/stores/session';

	interface Props {
		title: string;
		children?: Snippet;
	}

	let { title, children }: Props = $props();
</script>

<div class="gate">
	<header class="gate__header">
		<Logo />
		{#if $currentUser}
			<button type="button" class="btn-ghost gate__signout" onclick={signOut}>Sign out</button>
		{/if}
	</header>
	<main class="gate__body">
		<Crate />
		<h1>{title}</h1>
		{#if children}
			<div class="gate__action">
				{@render children()}
			</div>
		{/if}
	</main>
</div>

<style lang="scss">
	.gate {
		display: flex;
		flex-direction: column;
		flex: 1;
		min-height: 100vh;
		background: $neutral-50;

		&__header {
			display: flex;
			align-items: center;
			justify-content: space-between;
			padding: $space-5 $space-8;
		}

		&__body {
			flex: 1;
			display: flex;
			flex-direction: column;
			align-items: center;
			justify-content: center;
			gap: $space-5;
			padding: $space-8 $space-6;
			text-align: center;

			h1 {
				font-size: $text-2xl;
				font-weight: $font-bold;
				color: $neutral-900;
			}
		}

		&__action {
			width: 100%;
			max-width: 22rem;
			font-size: $text-sm;
			color: $neutral-500;
		}
	}
</style>
