<script lang="ts">
	import { api, type OverviewApp } from '$lib/api';
	import { fmtMs, fmtPct, fmtCount, fmtTs } from '$lib/format';
	import Beacon from '$lib/components/Beacon.svelte';
	import Sparkline from '$lib/components/Sparkline.svelte';

	let apps = $state<OverviewApp[] | null>(null);
	let error = $state<string | null>(null);
	let loaded = $state(false);

	async function load() {
		try {
			apps = await api.overview();
			error = null;
		} catch {
			error = 'Could not load the overview. Is the server running?';
		} finally {
			loaded = true;
		}
	}

	async function toggle(app: OverviewApp) {
		try {
			const res = await api.toggleApp(app.id);
			app.enabled = res.enabled;
			if (!res.enabled) app.status = 'unknown';
		} catch {
			error = 'Could not change monitoring for this app.';
		}
	}

	$effect(() => {
		load();
	});

	const upCount = $derived(apps?.filter((a) => a.status === 'up' && a.enabled).length ?? 0);
</script>

<svelte:head>
	<title>Dashboard · Vigilix</title>
</svelte:head>

{#if !loaded}
	<p class="note">Loading…</p>
{:else if error}
	<p class="note error" role="alert">
		{error}
		<button class="btn" onclick={load}>Retry</button>
	</p>
{:else if apps && apps.length === 0}
	<div class="empty">
		<h1>Nothing is being watched yet</h1>
		<p>Once Vigilix discovers applications on your Coolify instance, they appear here.</p>
	</div>
{:else if apps}
	<p class="tally">
		{upCount} of {apps.filter((a) => a.enabled).length} up
	</p>
	<div class="grid">
		{#each apps as app (app.id)}
			<article class="tile" class:disabled={!app.enabled}>
				<div class="spine {app.status}" aria-hidden="true"></div>
				<div class="body">
					<header class="head">
						<div class="ident">
							<h2>{app.name}</h2>
							<a class="url" href={app.url} target="_blank" rel="noreferrer">{app.url}</a>
						</div>
						<Beacon status={app.enabled ? app.status : 'unknown'} />
					</header>
					<div class="readout">
						<span class="ms" class:down={app.status === 'down'}>{fmtMs(app.response_ms)}</span>
						<span class="ms-label">response</span>
					</div>
					<dl class="stats">
						<div>
							<dt>Uptime, 24 h</dt>
							<dd>{fmtPct(app.uptime_24h)}</dd>
						</div>
						<div>
							<dt>Uptime, 7 d</dt>
							<dd>{fmtPct(app.uptime_7d)}</dd>
						</div>
						<div>
							<dt>Visitors, 7 d</dt>
							<dd>{fmtCount(app.visitors_7d.reduce((a, b) => a + b, 0))}</dd>
						</div>
					</dl>
					{#if app.enabled}
						<div
							class="spark"
							title="Each point is one calendar day, bucketed by the server's configured timezone. Log timestamps in the request log are shown in your local time."
						>
							<Sparkline values={app.visitors_7d} />
							<span class="spark-label">visitors per calendar day · last 7 days</span>
						</div>
					{/if}
					{#if app.last_error}
						<p class="err" class:stale={app.status === 'up'}>
							<strong>{fmtTs(app.last_error.ts)}</strong>
							{app.last_error.message}
						</p>
					{/if}
					<footer class="foot">
						<button class="btn tiny" onclick={() => toggle(app)}>
							{app.enabled ? 'Disable monitoring' : 'Enable monitoring'}
						</button>
						<a class="logs-link" href={`/logs?app=${app.id}`}>Request log</a>
					</footer>
				</div>
			</article>
		{/each}
	</div>
{/if}

<style>
	.tally {
		margin: 0 0 1.25rem;
		color: var(--muted);
		font-family: var(--font-mono);
		font-size: 0.85rem;
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
		gap: 1rem;
	}
	.tile {
		display: flex;
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--radius);
		overflow: hidden;
	}
	.spine {
		width: 5px;
		flex: none;
	}
	.spine.up {
		background: var(--up);
	}
	.spine.down {
		background: var(--down);
	}
	.spine.unknown {
		background: var(--border);
	}
	.tile.disabled {
		opacity: 0.55;
	}
	.body {
		flex: 1;
		display: flex;
		flex-direction: column;
		gap: 0.9rem;
		padding: 1rem 1.15rem;
		min-width: 0;
	}
	.head {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 0.75rem;
	}
	.ident {
		min-width: 0;
	}
	h2 {
		margin: 0;
		font-size: 1.05rem;
		font-weight: 600;
		letter-spacing: -0.01em;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.url {
		display: block;
		color: var(--muted);
		font-size: 0.8rem;
		font-family: var(--font-mono);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.readout {
		display: flex;
		align-items: baseline;
		gap: 0.6rem;
	}
	.ms {
		font-family: var(--font-mono);
		font-size: 2.15rem;
		font-weight: 500;
		letter-spacing: -0.03em;
		line-height: 1;
	}
	.ms.down {
		color: var(--down);
	}
	.ms-label {
		color: var(--faint);
		font-size: 0.8rem;
	}
	.stats {
		display: flex;
		gap: 1.5rem;
		margin: 0;
	}
	.stats dt {
		color: var(--faint);
		font-size: 0.78rem;
		margin-bottom: 0.15rem;
	}
	.stats dd {
		margin: 0;
		font-family: var(--font-mono);
		font-size: 0.95rem;
	}
	.spark {
		border-top: 1px solid var(--border-soft);
		padding-top: 0.6rem;
	}
	.spark-label {
		display: block;
		margin-top: 0.3rem;
		color: var(--faint);
		font-size: 0.75rem;
	}
	.err {
		margin: 0;
		padding: 0.55rem 0.75rem;
		border: 1px solid color-mix(in srgb, var(--down) 40%, var(--border));
		border-radius: var(--radius);
		background: color-mix(in srgb, var(--down) 8%, transparent);
		color: var(--muted);
		font-size: 0.83rem;
		overflow: hidden;
		text-overflow: ellipsis;
		display: -webkit-box;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		-webkit-box-orient: vertical;
	}
	.err strong {
		color: var(--down);
		font-weight: 500;
		font-family: var(--font-mono);
		font-size: 0.75rem;
		margin-right: 0.4rem;
	}
	.err.stale {
		border-color: var(--border-soft);
		background: transparent;
		color: var(--faint);
	}
	.err.stale strong {
		color: var(--faint);
	}
	.foot {
		display: flex;
		align-items: center;
		justify-content: space-between;
		margin-top: auto;
	}
	.tiny {
		padding: 0.3rem 0.7rem;
		font-size: 0.82rem;
	}
	.logs-link {
		font-size: 0.85rem;
	}
	.note {
		color: var(--muted);
		display: flex;
		gap: 1rem;
		align-items: center;
	}
	.empty {
		max-width: 26rem;
		margin: 4rem auto;
		text-align: center;
		color: var(--muted);
	}
	.empty h1 {
		color: var(--text);
		font-size: 1.3rem;
		font-weight: 600;
	}
</style>
