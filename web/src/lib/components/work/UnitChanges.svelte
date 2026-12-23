<script lang="ts">
	import type { UnitRecord } from '#lib/api/types';
	import {
		changesOf,
		folderGroups,
		folderOf,
		nameOf,
		sortedFiles,
		statusLabel,
		statusLetter,
		stepped,
		totalsOf,
		type ChangedFile
	} from '#lib/work/changes';
	import { formatAt } from '#lib/work/journal';

	interface Props {
		record: UnitRecord | null;
	}

	let { record }: Props = $props();

	const SIGNS = { added: '+', removed: '−', context: '', hunk: '', note: '\\' };

	const changes = $derived(record ? changesOf(record.text) : null);
	const files = $derived(sortedFiles(changes?.files ?? []));
	const totals = $derived(totalsOf(files));

	let chosen = $state('');

	const at = $derived(Math.max(0, files.findIndex((file) => file.path === chosen)));
	const shown = $derived(files[at]);
	function step(by: number) {
		chosen = files[stepped(at, by, files.length)].path;
	}
</script>

{#snippet mark(file: ChangedFile)}
	<span class="mark mark--{file.status}" role="img" aria-label={statusLabel(file.status)}>{statusLetter(file.status)}</span>
{/snippet}

{#snippet counts(added: number, removed: number)}
	{#if added}<span class="added">+{added}</span>{/if}
	{#if removed}<span class="removed">−{removed}</span>{/if}
{/snippet}

{#snippet path(file: ChangedFile)}
	<span class="path" title={file.path}>
		{#if folderOf(file.path)}<span class="path__folder"><bdi>{folderOf(file.path)}</bdi></span>{/if}
		<span class="path__name">{nameOf(file.path)}</span>
	</span>
{/snippet}

{#snippet diff(file: ChangedFile)}
	{#if file.from}<p class="note note--inset">Renamed from {file.from}</p>{/if}
	{#if file.binary}
		<p class="note note--inset">Binary file</p>
	{:else if file.lines.length}
		<div class="diff">
			<div class="diff__lines">
				{#each file.lines as line, index (index)}
					<div class="line line--{line.kind}">
						<span class="line__number">{line.old}</span>
						<span class="line__number">{line.new}</span>
						<span class="line__sign">{SIGNS[line.kind]}</span>
						<span class="line__text">{line.text}</span>
					</div>
				{/each}
			</div>
		</div>
	{:else if !file.from}
		<p class="note note--inset">No content</p>
	{/if}
{/snippet}

<section class="changes changes--timeline" aria-label="Changes">
	{#if !record || !changes}
		<p class="note">No changes are recorded yet.</p>
	{:else}
		<div class="changes__head">
			{#if files.length}
				<strong>{totals.label}</strong>
				<span class="changes__totals">{@render counts(totals.added, totals.removed)}</span>
			{/if}
			<span class="note">{record.actor} · {formatAt(record.at)}</span>
		</div>
		{#if changes.tooLarge}
			<p class="note">The changes are too large to keep.</p>
		{:else if !shown}
			<p class="note">No file changed.</p>
		{:else}
			<div class="split">
				<nav class="split__files" aria-label="Changed files">
					{#each folderGroups(files) as group (group.folder)}
						<div>
							<p class="split__folder" title={group.folder || '/'}><bdi>{group.folder || '/'}</bdi></p>
							{#each group.files as file (file.path)}
								<button type="button" class="pick" title="Show {file.path}" aria-pressed={file.path === shown.path} onclick={() => (chosen = file.path)}>
									{@render mark(file)}
									<span class="pick__name">{nameOf(file.path)}</span>
									{@render counts(file.added, file.removed)}
								</button>
							{/each}
						</div>
					{/each}
				</nav>
				<div class="split__diff">
					<div class="split__bar">
						{@render path(shown)}
						<span class="status status--{shown.status}">{statusLabel(shown.status)}</span>
						<span class="note">{at + 1} of {files.length}</span>
						<button type="button" class="btn-secondary split__step" aria-label="Previous file" title="Previous file" onclick={() => step(-1)}>↑</button>
						<button type="button" class="btn-secondary split__step" aria-label="Next file" title="Next file" onclick={() => step(1)}>↓</button>
					</div>
					{@render diff(shown)}
				</div>
			</div>
		{/if}
	{/if}
</section>

<style lang="scss">
	.changes {
		display: flex;
		flex: 1 1 0;
		flex-direction: column;
		gap: $space-2;
		min-height: 10rem;
		overflow-y: auto;
		@include scrollbar-thin;

		> :global(*) { flex-shrink: 0; }

		&--timeline {
			flex: none;
			min-height: 0;
			overflow: visible;

			@include lg {
				flex: 1 1 0;
				overflow: hidden;

				.split {
					flex: 1;
					flex-wrap: nowrap;
					min-height: 0;
				}

				.split__files {
					flex: 0 0 18rem;
					overflow-y: auto;
					@include scrollbar-thin;
				}

				.split__diff {
					display: flex;
					flex: 1;
					flex-direction: column;
				}

				.diff {
					flex: 1;
					min-height: 0;
					max-height: none;
				}
			}
		}

		&__head {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: $space-1 $space-3;
			color: $neutral-900;
		}

		&__totals {
			display: inline-flex;
			gap: $space-2;
		}

	}

	.note {
		margin: 0;
		font-size: $text-xs;
		color: $neutral-500;

		&--inset { padding: $space-2 $space-3; }
	}

	.added,
	.removed {
		flex: none;
		font-family: $font-mono;
		font-size: $text-xs;
	}

	.added { color: $success-700; }
	.removed { color: $error-700; }

	.mark {
		@include flex-center;
		flex: none;
		width: 1.25rem;
		height: 1.25rem;
		font-size: $text-xs;
		font-weight: $font-bold;
		border-radius: $radius-md;
	}

	.mark,
	.status {
		color: $neutral-700;
		background: $neutral-100;

		&--added { color: $success-700; background: $success-50; }
		&--modified { color: $warning-700; background: $warning-50; }
		&--deleted { color: $error-700; background: $error-50; }
	}

	.status { @include badge; }

	.path {
		display: flex;
		flex: 1 1 16rem;
		min-width: 0;
		font-family: $font-mono;
		font-size: $text-xs;

		&__folder {
			flex: 0 1 auto;
			min-width: 0;
			color: $neutral-500;
			text-align: left;
			direction: rtl;
			@include truncate;
		}

		&__name {
			flex: 0 0 auto;
			max-width: 100%;
			font-weight: $font-semibold;
			color: $neutral-900;
			@include truncate;
		}
	}

	.split {
		display: flex;
		flex-wrap: wrap;
		gap: 1px;
		overflow: hidden;
		background: $neutral-200;
		border: 1px solid $neutral-200;
		border-radius: $radius-lg;

		&__files {
			display: flex;
			flex: 1 1 14rem;
			flex-direction: column;
			gap: $space-3;
			min-width: 0;
			padding: $space-2;
			background: $neutral-0;
		}

		&__folder {
			margin: 0;
			padding: 0 $space-2;
			font-family: $font-mono;
			font-size: $text-xs;
			color: $neutral-500;
			text-align: left;
			direction: rtl;
			@include truncate;
		}

		&__diff {
			flex: 999 1 24rem;
			min-width: 0;
			background: $neutral-0;
		}

		&__bar {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: $space-2;
			padding: $space-2 $space-3;
			border-bottom: 1px solid $neutral-200;
		}

		&__step {
			justify-content: center;
			width: 2.25rem;
			height: 2.25rem;
			padding: 0;
		}
	}

	.pick {
		display: flex;
		align-items: center;
		gap: $space-2;
		width: 100%;
		min-height: 2.25rem;
		padding: 0 $space-2;
		text-align: left;
		color: $neutral-900;
		background: transparent;
		border: none;
		border-radius: $radius-md;
		cursor: pointer;

		&:hover { background: $neutral-100; }
		&:focus-visible { outline: 2px solid $primary-500; outline-offset: -2px; }

		&[aria-pressed='true'] {
			font-weight: $font-semibold;
			background: $primary-50;
		}

		&__name {
			flex: 1;
			min-width: 0;
			@include truncate;
		}
	}

	.diff {
		max-height: 32rem;
		overflow: auto;

		&__lines {
			width: max-content;
			min-width: 100%;
			padding-bottom: $space-1;
			font-family: $font-mono;
			font-size: $text-xs;
			line-height: 1.375rem;
		}
	}

	.line {
		display: flex;
		color: $neutral-800;

		&__number {
			flex: none;
			min-width: 2.5rem;
			padding-right: $space-2;
			color: $neutral-600;
			text-align: right;
			user-select: none;
		}

		&__sign {
			flex: none;
			width: 1.5rem;
			text-align: center;
			user-select: none;
		}

		&__text {
			padding-right: $space-4;
			white-space: pre;
		}

		&--added { background: $success-50; }
		&--removed { background: $error-50; }
		&--hunk { color: $primary-700; background: $primary-50; }
		&--note { color: $neutral-500; }
	}
</style>
