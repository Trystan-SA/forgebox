<script lang="ts">
	import { page } from '$app/state';
	import Gate from '$lib/components/Gate.svelte';
	import { errorTitle } from '$lib/work/errors';
</script>

<Gate title={errorTitle(page.status)}>
	<a href="/dashboard" class="btn-primary">Dashboard</a>
</Gate>
