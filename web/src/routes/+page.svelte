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

	const watched = $derived(apps?.filter((a) => a.enabled) ?? []);
	const upCount = $derived(watched.filter((a) => a.status === 'up').length);
	const allUp = $derived(watched.length > 0 && upCount === watched.length);
</script>

<svelte:head>
	<title>Dashboard · Vigilix</title>
</svelte:head>

{#if !loaded}
	<p class="note">Loading…</p>
{:else if error}
	<p class="note error" role="alert">
		{error}
		<button class="btn tiny" onclick={load}>Retry</button>
	</p>
{:else if apps && apps.length === 0}
	<div class="empty glass">
		<h1>Nothing is being watched yet</h1>
		<p>Once Vigilix discovers applications on your Coolify instance, they appear here.</p>
	</div>
{:else if apps}
	<p class="tally">
		<span class="dot" class:ok={allUp} class:warn={!allUp} aria-hidden="true"></span>
		<strong>{upCount}</strong> of {watched.length} up
	</p>
	<div class="grid">
		{#each apps as app, i (app.id)}
			<article
				class="tile glass"
				class:disabled={!app.enabled}
				class:down={app.status === 'down' && app.enabled}
				style="--i: {i}"
			>
				<header class="head">
					<div class="ident">
						<h2>
							{app.name}
							{#if app.kind !== 'app'}
								<span class="kind">{app.kind === 'self' ? 'coolify' : 'service'}</span>
							{/if}
						</h2>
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
						<dt>24 h uptime</dt>
						<dd>{fmtPct(app.uptime_24h)}</dd>
					</div>
					<div>
						<dt>7 d uptime</dt>
						<dd>{fmtPct(app.uptime_7d)}</dd>
					</div>
					<div>
						<dt>7 d visitors</dt>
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
					<a class="logs-link" href={`/logs?app=${app.id}`}>Request log</a>
					<button class="btn tiny btn-ghost" onclick={() => toggle(app)}>
						{app.enabled ? 'Disable monitoring' : 'Enable monitoring'}
					</button>
				</footer>
			</article>
		{/each}
	</div>
{/if}

<style>
	.tally {
		display: flex;
		align-items: center;
		gap: 0.55rem;
		margin: 0 0 1.1rem;
		color: var(--muted);
		font-size: 0.92rem;
	}
	.tally strong {
		color: var(--text);
		font-family: var(--font-mono);
	}
	.dot {
		width: 7px;
		height: 7px;
		border-radius: 50%;
		flex: none;
	}
	.dot.ok {
		background: var(--up);
		box-shadow: 0 0 10px color-mix(in srgb, var(--up) 70%, transparent);
	}
	.dot.warn {
		background: var(--down);
		box-shadow: 0 0 10px color-mix(in srgb, var(--down) 70%, transparent);
	}

	.grid {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
		gap: 1.1rem;
	}

	.tile {
		display: flex;
		flex-direction: column;
		gap: 1rem;
		padding: 1.15rem 1.2rem 1.05rem;
		animation: lift 460ms var(--spring) both;
		animation-delay: calc(var(--i) * 55ms);
		transition:
			transform 300ms var(--spring),
			box-shadow 240ms ease,
			border-color 240ms ease;
	}

	@keyframes lift {
		from {
			opacity: 0;
			transform: translateY(12px);
		}
		to {
			opacity: 1;
			transform: none;
		}
	}

	.tile:hover {
		transform: translateY(-3px) scale(1.004);
		box-shadow: var(--shadow-lift);
		border-color: var(--edge-strong);
	}

	.tile:active {
		transform: translateY(-1px) scale(0.998);
	}

	.tile.down {
		border-color: color-mix(in srgb, var(--down) 34%, var(--edge));
	}

	.tile.disabled {
		opacity: 0.5;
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
		font-size: 1.06rem;
		font-weight: 600;
		letter-spacing: -0.012em;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.kind {
		display: inline-block;
		vertical-align: 0.12em;
		margin-left: 0.4rem;
		padding: 0.02rem 0.4rem;
		border-radius: 6px;
		border: 1px solid var(--edge);
		background: rgba(255, 255, 255, 0.05);
		color: var(--faint);
		font-family: var(--font-mono);
		font-size: 0.68rem;
		font-weight: 400;
		letter-spacing: 0;
	}

	.url {
		display: block;
		color: var(--faint);
		font-size: 0.78rem;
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
		font-size: 2.35rem;
		font-weight: 500;
		letter-spacing: -0.035em;
		line-height: 1;
		background: linear-gradient(180deg, #ffffff, #b9c6d8);
		-webkit-background-clip: text;
		background-clip: text;
		color: transparent;
	}

	.ms.down {
		background: none;
		color: var(--down);
	}

	.ms-label {
		color: var(--faint);
		font-size: 0.78rem;
	}

	.stats {
		display: grid;
		grid-template-columns: repeat(3, 1fr);
		gap: 0.75rem;
		margin: 0;
		padding: 0.7rem 0;
		border-top: 1px solid rgba(255, 255, 255, 0.06);
		border-bottom: 1px solid rgba(255, 255, 255, 0.06);
	}

	.stats dt {
		color: var(--faint);
		font-size: 0.73rem;
		margin-bottom: 0.2rem;
	}

	.stats dd {
		margin: 0;
		font-family: var(--font-mono);
		font-size: 0.95rem;
		color: var(--text);
	}

	.spark {
		padding-top: 0.1rem;
	}

	.spark-label {
		display: block;
		margin-top: 0.35rem;
		color: var(--faint);
		font-size: 0.72rem;
	}

	.err {
		margin: 0;
		padding: 0.5rem 0.7rem;
		border: 1px solid color-mix(in srgb, var(--down) 38%, var(--edge));
		border-radius: var(--radius-row);
		background: color-mix(in srgb, var(--down) 11%, transparent);
		color: var(--muted);
		font-size: 0.82rem;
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
		font-size: 0.73rem;
		margin-right: 0.4rem;
	}

	.err.stale {
		border-color: rgba(255, 255, 255, 0.06);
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
		gap: 0.5rem;
	}

	.logs-link {
		font-size: 0.86rem;
	}

	.empty {
		max-width: 28rem;
		margin: 4rem auto;
		padding: 2.2rem 2rem;
		text-align: center;
		color: var(--muted);
	}

	.empty h1 {
		color: var(--text);
		font-size: 1.24rem;
		font-weight: 600;
		margin: 0 0 0.5rem;
	}
</style>
