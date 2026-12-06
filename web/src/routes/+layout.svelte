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
		{ href: '/security', label: 'Security' },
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
		<header class="glass">
			<a class="brand" href="/">
				<span class="mark" aria-hidden="true"></span>
				Vigilix
			</a>
			<nav aria-label="Main">
				{#each nav as item (item.href)}
					<a href={item.href} class:active={page.url.pathname === item.href} aria-current={page.url.pathname === item.href ? 'page' : undefined}>
						{item.label}
					</a>
				{/each}
			</nav>
			<button class="btn btn-ghost signout" onclick={signOut}>Sign out</button>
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
		padding: 1rem 1.25rem 3rem;
		gap: 1.5rem;
	}

	header {
		position: sticky;
		top: 1rem;
		z-index: 20;
		display: flex;
		align-items: center;
		gap: 1.75rem;
		padding: 0.55rem 0.7rem 0.55rem 1.1rem;
		max-width: 1240px;
		width: 100%;
		margin: 0 auto;
		border-radius: 16px;
	}

	.brand {
		display: inline-flex;
		align-items: center;
		gap: 0.55rem;
		font-weight: 600;
		font-size: 1.02rem;
		letter-spacing: -0.015em;
		color: var(--text);
	}

	.brand:hover {
		text-decoration: none;
	}

	.mark {
		width: 9px;
		height: 9px;
		border-radius: 50%;
		background: var(--up);
		box-shadow:
			0 0 0 3px color-mix(in srgb, var(--up) 18%, transparent),
			0 0 14px color-mix(in srgb, var(--up) 55%, transparent);
	}

	nav {
		display: flex;
		gap: 0.15rem;
		flex: 1;
		padding: 0.15rem;
		border-radius: 11px;
		background: rgba(0, 0, 0, 0.22);
		border: 1px solid rgba(255, 255, 255, 0.05);
		width: fit-content;
	}

	nav a {
		color: var(--muted);
		padding: 0.34rem 0.95rem;
		border-radius: 9px;
		font-weight: 500;
		font-size: 0.92rem;
		transition:
			color 140ms ease,
			background 140ms ease;
	}

	nav a:hover {
		color: var(--text);
		text-decoration: none;
		background: var(--glass-2);
	}

	nav a.active {
		color: var(--text);
		background: var(--glass-3);
		box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.14);
	}

	.signout {
		margin-left: auto;
		padding: 0.35rem 0.85rem;
		font-size: 0.88rem;
	}

	main {
		flex: 1;
		width: 100%;
		max-width: 1240px;
		margin: 0 auto;
	}

	@media (max-width: 680px) {
		.shell {
			padding: 0.75rem 0.85rem 2.5rem;
			gap: 1rem;
		}

		header {
			position: static;
			flex-wrap: wrap;
			gap: 0.6rem;
			padding: 0.6rem 0.85rem;
		}

		nav {
			order: 3;
			width: 100%;
		}

		nav a {
			flex: 1;
			text-align: center;
		}

		.signout {
			margin-left: auto;
		}
	}
</style>
