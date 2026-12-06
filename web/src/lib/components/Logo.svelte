<span class="logo">
	<span class="logo__mark">
		<svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
			<path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z" />
		</svg>
	</span>
	<span class="logo__name">ForgeBox</span>
</span>

<style lang="scss">
	.logo {
		display: inline-flex;
		align-items: center;
		gap: $space-2;

		&__mark {
			@include flex-center;
			width: 2.25rem;
			height: 2.25rem;
			color: $primary-600;
			background: $primary-50;
			border-radius: $radius-xl;
		}

		&__name {
			font-size: $text-lg;
			font-weight: $font-bold;
			color: $neutral-900;
		}
	}
</style>
