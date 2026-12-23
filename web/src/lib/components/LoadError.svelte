<script lang="ts">
	interface Props {
		message: string;
		action?: string;
		busy?: boolean;
		hint?: string;
		onaction: () => void;
	}

	let { message, action = 'Retry', busy = false, hint = 'Load again', onaction }: Props = $props();
</script>

<div class="load-error" role="alert">
	<span class="load-error__message">{message}</span>
	<button type="button" title={hint} class="btn-secondary load-error__action" onclick={onaction} disabled={busy}>
		{action}
	</button>
</div>

<style lang="scss">
	.load-error {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: $space-2 $space-3;
		padding: $space-2 $space-2 $space-2 $space-3;
		font-size: $text-sm;
		color: $error-700;
		background: $error-50;
		border: 1px solid $error-100;
		border-radius: $radius-lg;

		&__message {
			flex: 1 1 12rem;
			overflow-wrap: break-word;
		}

		&__action {
			flex-shrink: 0;
		}
	}
</style>
