<script lang="ts">
	interface Props {
		name: string;
	}

	let { name }: Props = $props();

	const colors: Record<string, string> = {
		anthropic: 'badge--amber',
		openai: 'badge--emerald',
		google: 'badge--blue',
		ollama: 'badge--purple',
		bedrock: 'badge--orange',
		vertex: 'badge--cyan',
		openrouter: 'badge--pink'
	};

	const colorClass = $derived(colors[name.toLowerCase()] ?? 'badge--neutral');
</script>

<span class="badge {colorClass}">{name}</span>

<style lang="scss">
	.badge {
		@include badge;

		&--amber { background: $tag-amber-bg; color: $tag-amber-text; }
		&--emerald { background: $success-100; color: $success-700; }
		&--blue { background: $info-100; color: $info-600; }
		&--purple { background: $tag-purple-bg; color: $tag-purple-text; }
		&--orange { background: $tag-orange-bg; color: $tag-orange-text; }
		&--cyan { background: $tag-cyan-bg; color: $tag-cyan-text; }
		&--pink { background: $tag-pink-bg; color: $tag-pink-text; }
		&--neutral { background: $neutral-100; color: $neutral-700; }
	}
</style>
