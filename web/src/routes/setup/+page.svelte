<script lang="ts">
	import { setupAccount, verifySetupPassword } from '#lib/api/client';
	import { auth, isAuthenticated } from '#lib/stores/auth';
	import { goto } from '$app/navigation';
	import { failureMessage } from '#lib/work/errors';

	let name = $state('');
	let email = $state('');
	let password = $state('');
	let setupPassword = $state('');
	let error = $state<string | null>(null);
	let loading = $state(false);
	let step = $state<'credentials' | 'account'>('credentials');

	$effect(() => {
		if ($isAuthenticated) {
			goto('/dashboard');
		}
	});

	async function handleNext(e: Event) {
		e.preventDefault();
		if (!setupPassword.trim()) return;

		loading = true;
		error = null;

		try {
			await verifySetupPassword(setupPassword.trim());
			step = 'account';
		} catch (err) {
			error = failureMessage('Cannot continue', err);
		} finally {
			loading = false;
		}
	}

	function handleBack() {
		error = null;
		step = 'credentials';
	}

	async function handleSubmit(e: Event) {
		e.preventDefault();
		if (!name.trim() || !email.trim() || !password.trim()) return;

		loading = true;
		error = null;

		try {
			await setupAccount({
				name: name.trim(),
				email: email.trim(),
				password: password.trim(),
				setup_password: setupPassword.trim()
			});
			await auth.login(email.trim(), password.trim());
		} catch (err) {
			error = failureMessage('Setup not finished', err);
		} finally {
			loading = false;
		}
	}
</script>

<div class="setup">
	<div class="form-panel">
		<div class="form-wrap">
			{#if step === 'credentials'}
				<h2>First-time setup</h2>
				<p class="subtitle">Enter the setup password from your server configuration.</p>

				{#if error}
					<div class="error-msg">{error}</div>
				{/if}

				<form onsubmit={handleNext}>
					<label class="field">
						<span>Setup password</span>
						<input type="password" bind:value={setupPassword} disabled={loading} required />
					</label>

					<button type="submit" class="btn-primary submit-btn" disabled={loading}>
						{#if loading}
							<span class="spinner"></span>
							Checking
						{:else}
							Continue
							<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="9 18 15 12 9 6" /></svg>
						{/if}
					</button>
				</form>
			{:else}
				<button class="back-btn" onclick={handleBack}>
					<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="15 18 9 12 15 6" /></svg>
					Back
				</button>
				<h2>Create admin account</h2>

				{#if error}
					<div class="error-msg">{error}</div>
				{/if}

				<form onsubmit={handleSubmit}>
					<label class="field">
						<span>Full name</span>
						<input type="text" bind:value={name} placeholder="Jane Smith" disabled={loading} required />
					</label>

					<label class="field">
						<span>Email address</span>
						<input type="email" bind:value={email} placeholder="admin@yourcompany.com" disabled={loading} required />
					</label>

					<label class="field">
						<span>Password</span>
						<input type="password" bind:value={password} placeholder="Choose a strong password" disabled={loading} required minlength="8" />
					</label>

					<button type="submit" class="btn-primary submit-btn" disabled={loading}>
						{#if loading}
							<span class="spinner"></span>
							Creating
						{:else}
							Create account
						{/if}
					</button>
				</form>
			{/if}
		</div>
	</div>
</div>

<style lang="scss">
	.setup {
		display: flex;
		min-height: 100vh;
	}

	.form-panel {
		flex: 1;
		display: flex;
		align-items: center;
		justify-content: center;
		padding: $space-10;
		background: $neutral-50;
	}

	@media (max-width: $bp-md) {
		.form-panel {
			padding: $space-6;
		}
	}

	.form-wrap {
		width: 100%;
		max-width: 400px;
	}

	.form-wrap h2 {
		font-size: $text-2xl;
		font-weight: $font-bold;
		color: $neutral-900;
		margin-bottom: $space-2;
	}

	.subtitle {
		font-size: $text-sm;
		color: $neutral-500;
		line-height: $leading-relaxed;
		margin-bottom: $space-6;
	}

	.error-msg {
		padding: $space-3;
		margin-bottom: $space-4;
		font-size: $text-sm;
		color: $error-700;
		background: $error-50;
		border: 1px solid $error-100;
		border-radius: $radius-lg;
	}

	form {
		display: flex;
		flex-direction: column;
		gap: $space-4;
	}

	.field {
		display: flex;
		flex-direction: column;
		gap: $space-1;
	}

	.field span {
		font-size: $text-sm;
		font-weight: $font-medium;
		color: $neutral-700;
	}

	.field input {
		@include input-base;
	}

	.submit-btn {
		width: 100%;
		margin-top: $space-2;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: $space-2;
	}

	.back-btn {
		display: inline-flex;
		align-items: center;
		gap: $space-1;
		font-size: $text-sm;
		color: $neutral-500;
		background: none;
		border: none;
		cursor: pointer;
		padding: 0;
		margin-bottom: $space-4;
		transition: color $transition-fast;
	}

	.back-btn:hover {
		color: $neutral-700;
	}

	.spinner {
		display: inline-block;
		width: 16px;
		height: 16px;
		border: 2px solid rgba(255, 255, 255, 0.3);
		border-top-color: $neutral-0;
		border-radius: $radius-full;
		animation: spin 0.6s linear infinite;
	}

	@keyframes spin {
		to { transform: rotate(360deg); }
	}
</style>
