<script lang="ts">
	import { page } from '$app/state';
	import { HOME_PATH } from '#lib/work/nav';
	import Gate from '#lib/components/Gate.svelte';
	import { errorTitle } from '#lib/work/errors';
</script>

<Gate title={errorTitle(page.status)}>
	<a href={HOME_PATH} class="btn-primary">Factory</a>
</Gate>
