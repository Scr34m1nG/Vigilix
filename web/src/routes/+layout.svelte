<script lang="ts">
	import '@fontsource/ibm-plex-sans/400.css';
	import '@fontsource/ibm-plex-sans/500.css';
	import '@fontsource/ibm-plex-sans/600.css';
	import '@fontsource/ibm-plex-mono/400.css';
	import '@fontsource/ibm-plex-mono/500.css';
	import '../app.css';
	import { page } from '$app/state';
	import { api } from '$lib/api';

	let { children } = $props();

	const isLogin = $derived(page.url.pathname === '/login');
	const nav = [
		{ href: '/', label: 'Dashboard' },
		{ href: '/logs', label: 'Logs' },
		{ href: '/sql', label: 'SQL' }
	];

	async function signOut() {
		try {
			await api.logout();
		} finally {
			window.location.href = '/login';
		}
	}
</script>

<svelte:head>
	<title>Vigilix</title>
	<meta name="description" content="Self-hosted monitoring for your own web apps" />
</svelte:head>

{#if isLogin}
	{@render children()}
{:else}
	<div class="shell">
		<header>
			<a class="brand" href="/">
				<span class="mark" aria-hidden="true"></span>
				Vigilix
			</a>
			<nav>
				{#each nav as item (item.href)}
					<a href={item.href} class:active={page.url.pathname === item.href}>{item.label}</a>
				{/each}
			</nav>
			<button class="btn signout" onclick={signOut}>Sign out</button>
		</header>
		<main>
			{@render children()}
		</main>
	</div>
{/if}

<style>
	.shell {
		min-height: 100vh;
		display: flex;
		flex-direction: column;
	}
	header {
		display: flex;
		align-items: center;
		gap: 2rem;
		padding: 0.65rem 1.5rem;
		border-bottom: 1px solid var(--border);
		background: var(--surface);
	}
	.brand {
		display: inline-flex;
		align-items: center;
		gap: 0.55rem;
		font-weight: 600;
		font-size: 1.05rem;
		letter-spacing: -0.01em;
		color: var(--text);
	}
	.brand:hover {
		text-decoration: none;
	}
	.mark {
		width: 10px;
		height: 10px;
		border-radius: 50%;
		background: var(--up);
		box-shadow: 0 0 0 3px color-mix(in srgb, var(--up) 20%, transparent);
	}
	nav {
		display: flex;
		gap: 0.25rem;
		flex: 1;
	}
	nav a {
		color: var(--muted);
		padding: 0.35rem 0.8rem;
		border-radius: var(--radius);
		font-weight: 500;
	}
	nav a:hover {
		color: var(--text);
		text-decoration: none;
		background: var(--raised);
	}
	nav a.active {
		color: var(--text);
		background: var(--raised);
	}
	.signout {
		margin-left: auto;
		padding: 0.35rem 0.85rem;
		font-size: 0.9rem;
	}
	main {
		flex: 1;
		width: 100%;
		max-width: 1200px;
		margin: 0 auto;
		padding: 1.75rem 1.5rem 3rem;
	}
	@media (max-width: 640px) {
		header {
			flex-wrap: wrap;
			gap: 0.75rem;
		}
	}
</style>
