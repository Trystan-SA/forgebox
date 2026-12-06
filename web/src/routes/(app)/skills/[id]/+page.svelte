<script lang="ts">
	import { page } from '$app/state';
	import SkillEditor from '#lib/components/skills/SkillEditor.svelte';
</script>

{#key page.params.id}
	<SkillEditor id={page.params.id ?? null} />
{/key}
