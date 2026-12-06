<script lang="ts">
	import { goto } from '$app/navigation';
	import ProjectForm from '$lib/components/work/ProjectForm.svelte';
	import { userRole } from '$lib/stores/auth';
	import { canAddProject } from '$lib/work/projects';
</script>

<div class="new-project">
	<h1>New project</h1>
	{#if canAddProject($userRole)}
		<ProjectForm onadded={() => goto('/factory')} />
	{:else}
		<p>Only an administrator or a manager can add projects.</p>
	{/if}
</div>

<style lang="scss">
	.new-project {
		@include card;
		display: flex;
		flex-direction: column;
		gap: $space-4;
		max-width: 28rem;
		padding: $space-8;

		h1 {
			font-size: $text-2xl;
			font-weight: $font-bold;
			color: $neutral-900;
		}
	}
</style>
