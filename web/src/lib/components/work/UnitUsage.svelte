<script lang="ts">
	import type { UnitRecord, Usage } from '#lib/api/types';
	import { tokensLabel } from '#lib/work/run';
	import { spendOf } from '#lib/work/spend';

	let { records }: { records: UnitRecord[] } = $props();

	const spend = $derived(spendOf(records));
</script>

{#snippet counts(usage: Usage)}
	{#each [usage.input_tokens, usage.cache_write_tokens, usage.cache_read_tokens, usage.output_tokens] as count, at (at)}
		<td title={count.toLocaleString('en-US')}>{tokensLabel(count)}</td>
	{/each}
{/snippet}

{#if !spend.total}
	<p class="usage__note">No tokens reported yet.</p>
{:else}
	<div class="usage">
		<table class="usage__table">
			<thead>
				<tr>
					<th scope="col">Tool call</th>
					<th scope="col">Input</th>
					<th scope="col">Cache write</th>
					<th scope="col">Cache read</th>
					<th scope="col">Output</th>
				</tr>
			</thead>
			<tbody>
				{#each spend.calls as call (call.id)}
					<tr>
						<th scope="row">
							{#each call.tools as tool, at (at)}
								<span class="usage__tool" title={tool}>{tool}</span>
							{/each}
						</th>
						{@render counts(call.usage)}
					</tr>
				{/each}
				{#if spend.other}
					<tr class="usage__other">
						<th scope="row">No tool call</th>
						{@render counts(spend.other)}
					</tr>
				{/if}
			</tbody>
			<tfoot>
				<tr>
					<th scope="row">Total</th>
					{@render counts(spend.total)}
				</tr>
			</tfoot>
		</table>
	</div>
{/if}

<style lang="scss">
	.usage {
		min-height: 0;
		overflow: auto;
		@include scrollbar-thin;

		&__note {
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__table {
			width: 100%;
			min-width: 30rem;
			table-layout: fixed;
			border-collapse: collapse;
			font-size: $text-xs;

			th, td {
				padding: $space-1 $space-2;
				text-align: right;
				vertical-align: top;
				font-variant-numeric: tabular-nums;
				border-bottom: 1px solid $neutral-200;
			}

			td { width: 5.5rem; color: $neutral-900; }

			thead th {
				width: 5.5rem;
				font-weight: $font-medium;
				color: $neutral-500;
			}

			thead th:first-child { width: auto; }
			th:first-child { text-align: left; }
			tbody th { font-weight: $font-normal; }
			tfoot th, tfoot td { font-weight: $font-semibold; color: $neutral-900; }
		}

		&__tool {
			display: block;
			font-family: $font-mono;
			color: $neutral-700;
			@include truncate;
		}

		&__other th { color: $neutral-500; }
	}
</style>
