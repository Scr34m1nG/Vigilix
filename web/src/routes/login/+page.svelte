<script lang="ts">
	import { api, HttpError } from '$lib/api';

	let username = $state('');
	let password = $state('');
	let error = $state<string | null>(null);
	let busy = $state(false);

	async function submit(e: SubmitEvent) {
		e.preventDefault();
		error = null;
		busy = true;
		try {
			await api.login(username, password);
			window.location.href = '/';
		} catch (err) {
			error = err instanceof HttpError ? err.message : 'Could not reach the server. Is Vigilix running?';
			busy = false;
		}
	}
</script>

<svelte:head>
	<title>Sign in · Vigilix</title>
</svelte:head>

<main>
	<section aria-labelledby="signin">
		<p class="eyebrow" aria-hidden="true">
			<span class="mark"></span>
		</p>
		<h1 id="signin">Vigilix</h1>
		<p class="lede">Sign in to your monitoring dashboard.</p>
		<form onsubmit={submit}>
			<label>
				Username
				<input type="text" autocomplete="username" bind:value={username} required />
			</label>
			<label>
				Password
				<input type="password" autocomplete="current-password" bind:value={password} required />
			</label>
			{#if error}
				<p class="error" role="alert">{error}</p>
			{/if}
			<button class="btn btn-primary" type="submit" disabled={busy}>
				{busy ? 'Signing in…' : 'Sign in'}
			</button>
		</form>
	</section>
</main>

<style>
	main {
		min-height: 100vh;
		display: grid;
		place-items: center;
		padding: 1.5rem;
	}
	section {
		width: 100%;
		max-width: 21rem;
		padding: 2.25rem 2rem 2.5rem;
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--radius);
	}
	.eyebrow {
		margin: 0 0 0.75rem;
		line-height: 0;
	}
	.mark {
		display: inline-block;
		width: 11px;
		height: 11px;
		border-radius: 50%;
		background: var(--up);
		box-shadow: 0 0 0 4px color-mix(in srgb, var(--up) 20%, transparent);
	}
	h1 {
		margin: 0;
		font-size: 1.7rem;
		font-weight: 600;
		letter-spacing: -0.02em;
	}
	.lede {
		margin: 0.3rem 0 1.6rem;
		color: var(--muted);
	}
	form {
		display: flex;
		flex-direction: column;
		gap: 1rem;
	}
	label {
		display: flex;
		flex-direction: column;
		gap: 0.35rem;
		font-size: 0.9rem;
		font-weight: 500;
	}
	.error {
		margin: 0;
		padding: 0.55rem 0.75rem;
		border: 1px solid color-mix(in srgb, var(--down) 45%, var(--border));
		border-radius: var(--radius);
		background: color-mix(in srgb, var(--down) 10%, transparent);
		color: var(--down);
		font-size: 0.9rem;
	}
</style>
