<script lang="ts">
	import { goto } from '$app/navigation';
	import ProjectForm from '$lib/components/work/ProjectForm.svelte';
</script>

<div class="new-project">
	<h1>New project</h1>
	<ProjectForm onadded={() => goto('/factory')} />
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
