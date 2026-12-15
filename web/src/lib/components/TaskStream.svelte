<script lang="ts">
	import type { TaskEvent } from '#lib/api/types';
	import ToolApprovalCard from '#lib/components/ToolApprovalCard.svelte';
	import { sendMessage } from '#lib/stores/socket.svelte';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { toolInputArgs } from '#lib/api/tools';
	import { renderMarkdown } from '#lib/utils/markdown';

	interface Props {
		events: TaskEvent[];
		isRunning: boolean;
	}

	let { events, isRunning }: Props = $props();
	let container: HTMLDivElement | undefined = $state();

	const resolutions = $derived.by(() => {
		const acc: Record<string, { approved: boolean }> = {};
		for (const ev of events) {
			if (ev.type === 'tool_approval_resolved' && ev.approval_id) {
				acc[ev.approval_id] = { approved: !!ev.approved };
			}
		}
		return acc;
	});

	type RenderedItem =
		| { kind: 'prose'; html: string }
		| { kind: 'event'; event: TaskEvent };

	const renderedItems = $derived.by<RenderedItem[]>(() => {
		const out: RenderedItem[] = [];
		let proseBuf = '';
		for (const ev of events) {
			if (ev.type === 'text_delta') {
				proseBuf += ev.text ?? '';
				continue;
			}
			if (proseBuf.length > 0) {
				out.push({ kind: 'prose', html: renderMarkdown(proseBuf) });
				proseBuf = '';
			}
			out.push({ kind: 'event', event: ev });
		}
		if (proseBuf.length > 0) {
			out.push({ kind: 'prose', html: renderMarkdown(proseBuf) });
		}
		return out;
	});

	function handleApproval(decision: 'approve' | 'deny', approvalId: string) {
		if (!sendMessage('tool_approval', { approval_id: approvalId, decision })) {
			pushToast('Decision not sent: not connected. Try again once connected.', 'error', 5000);
		}
	}

	$effect(() => {
		if (events.length && container) {
			container.scrollTop = container.scrollHeight;
		}
	});
</script>

{#if events.length > 0 || isRunning}
	<div class="stream">
		<div class="stream__header">
			<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
				<polyline points="4 17 10 11 4 5" /><line x1="12" y1="19" x2="20" y2="19" />
			</svg>
			<span>Output</span>
			{#if isRunning}
				<span class="stream__live">
					<span class="stream__pulse"></span>
					Streaming
				</span>
			{/if}
		</div>

		<div class="stream__body" bind:this={container}>
			{#each renderedItems as item}
				{#if item.kind === 'prose'}
					<div class="stream__prose">{@html item.html}</div>
				{:else if item.event.type === 'tool_call'}
					<div class="stream__tool">
						<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
							<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z" />
						</svg>
						<div>
							<span class="stream__tool-name">{item.event.tool_call?.name}</span>
							<pre class="stream__tool-input">{item.event.tool_call?.input}</pre>
						</div>
					</div>
				{:else if item.event.type === 'tool_result'}
					<div class="stream__result" class:stream__result--error={item.event.result?.is_error}>
						{item.event.result?.content}
					</div>
				{:else if item.event.type === 'tool_pending_approval'}
					<div class="stream__approval">
						<ToolApprovalCard
							toolName={item.event.tool_call?.name ?? 'unknown'}
							inputArgs={item.event.tool_call ? toolInputArgs(item.event.tool_call.input) : {}}
							approvalId={item.event.approval_id ?? ''}
							resolved={item.event.approval_id ? resolutions[item.event.approval_id] ?? null : null}
							onresolve={handleApproval}
						/>
					</div>
				{:else if item.event.type === 'error'}
					<div class="stream__error">
						<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
							<circle cx="12" cy="12" r="10" /><line x1="12" y1="8" x2="12" y2="12" /><line x1="12" y1="16" x2="12.01" y2="16" />
						</svg>
						{item.event.error}
					</div>
				{:else if item.event.type === 'done'}
					<div class="stream__done">Task completed</div>
				{/if}
			{/each}
			{#if isRunning}
				<span class="stream__cursor"></span>
			{/if}
		</div>
	</div>
{/if}

<style lang="scss">
	.stream {
		@include card;
		overflow: hidden;

		&__header {
			@include flex-between;
			padding: $space-2 $space-4;
			border-bottom: 1px solid $neutral-200;
			background: $neutral-50;
			font-size: $text-sm;
			font-weight: $font-medium;
			color: $neutral-700;

			display: flex;
			align-items: center;
			gap: $space-2;
		}

		&__live {
			margin-left: auto;
			display: flex;
			align-items: center;
			gap: $space-1;
			font-size: $text-xs;
			color: $info-600;
		}

		&__pulse {
			width: 6px;
			height: 6px;
			border-radius: 50%;
			background: $info-600;
			animation: pulse 1.5s ease-in-out infinite;
		}

		&__body {
			max-height: 500px;
			overflow-y: auto;
			@include scrollbar-thin;
			background: $neutral-900;
			padding: $space-4;
			font-family: $font-mono;
			font-size: $text-sm;
		}

		&__tool {
			display: flex;
			align-items: flex-start;
			gap: $space-2;
			margin: $space-2 0;
			padding: $space-2;
			border: 1px solid $neutral-700;
			border-radius: $radius-md;
			background: $neutral-800;
			color: $primary-300;
		}

		&__tool-name {
			font-weight: $font-semibold;
			color: $primary-300;
		}

		&__tool-input {
			margin-top: $space-1;
			font-size: $text-xs;
			color: $neutral-400;
			overflow-x: auto;
		}

		&__result {
			margin: $space-1 0;
			padding: $space-2;
			border: 1px solid $neutral-700;
			border-radius: $radius-md;
			background: $neutral-800;
			color: $neutral-300;
			font-size: $text-xs;
			white-space: pre-wrap;

			&--error {
				border-color: $error-700;
				background: rgba($error-600, 0.15);
				color: $error-500;
			}
		}

		&__approval {
			margin: $space-2 0;
		}

		&__error {
			display: flex;
			align-items: center;
			gap: $space-2;
			margin: $space-2 0;
			color: $error-500;
		}

		&__done {
			margin-top: $space-3;
			padding-top: $space-2;
			border-top: 1px solid $neutral-700;
			font-size: $text-xs;
			color: $neutral-500;
		}

		&__cursor {
			display: inline-block;
			width: 8px;
			height: 16px;
			background: $neutral-400;
			animation: pulse 1s ease-in-out infinite;
		}

		&__prose {
			color: $neutral-100;
			font-family: $font-sans;
			font-size: $text-sm;
			line-height: 1.55;
			word-break: break-word;

			:global(p) {
				margin: 0 0 $space-2 0;
			}

			:global(h1),
			:global(h2),
			:global(h3) {
				margin: $space-3 0 $space-2 0;
				color: $neutral-50;
				font-weight: $font-semibold;
				line-height: 1.3;
			}

			:global(h1) {
				font-size: $text-lg;
			}

			:global(h2) {
				font-size: $text-base;
			}

			:global(h3) {
				font-size: $text-sm;
			}

			:global(ul),
			:global(ol) {
				margin: 0 0 $space-2 $space-4;
				padding: 0;
			}

			:global(li) {
				margin: $space-1 0;
			}

			:global(strong) {
				color: $neutral-0;
				font-weight: $font-semibold;
			}

			:global(em) {
				font-style: italic;
			}

			:global(code) {
				padding: 0 $space-1;
				border-radius: $radius-sm;
				background: $neutral-800;
				color: $primary-200;
				font-family: $font-mono;
				font-size: 0.9em;
			}

			:global(pre) {
				margin: $space-2 0;
				padding: $space-2;
				border: 1px solid $neutral-700;
				border-radius: $radius-md;
				background: $neutral-800;
				overflow-x: auto;

				:global(code) {
					padding: 0;
					background: transparent;
					color: $neutral-100;
					font-size: $text-xs;
				}
			}

			:global(a) {
				color: $primary-300;
				text-decoration: underline;

				&:hover {
					color: $primary-200;
				}
			}

			:global(blockquote) {
				margin: $space-2 0;
				padding-left: $space-3;
				border-left: 3px solid $neutral-600;
				color: $neutral-300;
			}
		}
	}

	@keyframes pulse {
		0%, 100% { opacity: 1; }
		50% { opacity: 0.4; }
	}
</style>
