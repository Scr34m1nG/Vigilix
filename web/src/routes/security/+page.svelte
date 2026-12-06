<script lang="ts">
	import { onMount } from 'svelte';
	import { api, type OverviewApp, type SecurityAttempts } from '$lib/api';
	import { countryCode, deviceLabel, fmtCount, fmtTs, fmtTsShort } from '$lib/format';

	const RANGES = [7, 30, 90];
	const PAGE_SIZE_FALLBACK = 50;

	let apps = $state<OverviewApp[]>([]);
	let selected = $state('');
	let days = $state(7);
	let onlyFailed = $state(true);
	let pageNo = $state(1);

	let report = $state<SecurityAttempts | null>(null);
	let loading = $state(false);
	let error = $state<string | null>(null);
	let openRows = $state<string[]>([]);

	async function loadApps() {
		try {
			apps = await api.overview();
		} catch {
			error = 'Could not load the target list.';
		}
	}

	async function load() {
		loading = true;
		error = null;
		openRows = [];
		try {
			report = await api.securityAttempts({
				days,
				page: pageNo,
				app_id: selected || undefined,
				only_failed: onlyFailed
			});
		} catch (err) {
			error = err instanceof Error ? err.message : 'Could not load login attempts.';
		} finally {
			loading = false;
		}
	}

	function applyFilters() {
		pageNo = 1;
		load();
	}

	function go(delta: number) {
		pageNo = Math.max(1, pageNo + delta);
		load();
	}

	function toggleRow(key: string) {
		openRows = openRows.includes(key) ? openRows.filter((k) => k !== key) : [...openRows, key];
	}

	const pageCount = $derived(
		report ? Math.max(1, Math.ceil(report.total / (report.page_size || PAGE_SIZE_FALLBACK))) : 1
	);

	onMount(() => {
		void (async () => {
			await loadApps();
			load();
		})();
	});
</script>

<svelte:head>
	<title>Security · Vigilix</title>
</svelte:head>

<section class="panel">
	<div class="toolbar">
		<label class="field">
			Range
			<select value={days} onchange={(e) => { days = Number(e.currentTarget.value); applyFilters(); }}>
				{#each RANGES as d (d)}
					<option value={d}>{d} days</option>
				{/each}
			</select>
		</label>

		<label class="field">
			Target
			<select value={selected} onchange={(e) => { selected = e.currentTarget.value; applyFilters(); }}>
				<option value="">All targets</option>
				{#each apps as app (app.id)}
					<option value={app.id}>{app.name}</option>
				{/each}
			</select>
		</label>

		<label class="toggle">
			<input type="checkbox" checked={onlyFailed} onchange={(e) => { onlyFailed = e.currentTarget.checked; applyFilters(); }} />
			Only failed
		</label>
	</div>

	{#if error}
		<p class="note error" role="alert">{error}</p>
	{:else if report}
		<dl class="summary">
			<div>
				<dt>Failed</dt>
				<dd class="bad">{fmtCount(report.summary.failed)}</dd>
			</div>
			<div>
				<dt>Succeeded</dt>
				<dd>{fmtCount(report.summary.success)}</dd>
			</div>
			<div>
				<dt>Unique IPs</dt>
				<dd>{fmtCount(report.summary.unique_ips)}</dd>
			</div>
			<div>
				<dt>Bot attempts</dt>
				<dd class="dim">{fmtCount(report.summary.bot_attempts)}</dd>
			</div>
		</dl>

		<p class="meta">
			<span><strong>{report.total}</strong> attempts</span>
			<span>
				Page {report.page} of {pageCount}
				<button class="btn tiny" onclick={() => go(-1)} disabled={report.page <= 1}>Previous</button>
				<button class="btn tiny" onclick={() => go(1)} disabled={report.page >= pageCount}>Next</button>
			</span>
		</p>

		<div class="tablewrap" class:busy={loading}>
			<table>
				<colgroup>
					<col style="width: 12%" />
					<col style="width: 14%" />
					<col style="width: 19%" />
					<col style="width: 7%" />
					<col style="width: 13%" />
					<col style="width: 5%" />
					<col style="width: 8%" />
					<col style="width: 7%" />
					<col style="width: 10%" />
					<col style="width: 5%" />
				</colgroup>
				<thead>
					<tr>
						<th>Time</th>
						<th>Target</th>
						<th>Path</th>
						<th>Status</th>
						<th>IP</th>
						<th>Country</th>
						<th>Browser</th>
						<th>OS</th>
						<th>Device</th>
						<th>Bot</th>
					</tr>
				</thead>
				<tbody>
					{#each report.entries as entry, i (`${entry.ts}-${i}`)}
						{@const key = `${entry.ts}-${i}`}
						{@const open = openRows.includes(key)}
						<tr class:open>
							<td class="mono dim" title={fmtTs(entry.ts)}>
								<button
									type="button"
									class="row-btn"
									aria-expanded={open}
									onclick={() => toggleRow(key)}
									title="Show the full user agent"
								>
									<span class="chev" aria-hidden="true"></span>
									{fmtTsShort(entry.ts)}
								</button>
							</td>
							<td class="cell" title={entry.app_name}>{entry.app_name}</td>
							<td class="mono cell" title={entry.path}>{entry.path}</td>
							<td>
								<span class="status {entry.status < 400 ? 'ok' : entry.status < 500 ? 'warn' : 'err'}">{entry.status}</span>
							</td>
							<td class="mono cell" title={entry.ip}>{entry.ip}</td>
							<td class="mono">{countryCode(entry.country)}</td>
							<td class="cell">{entry.browser ?? '—'}</td>
							<td class="cell">{entry.os ?? '—'}</td>
							<td>
								<span class="cell">{deviceLabel(entry.device, false)}</span>
							</td>
							<td>
								{#if entry.is_bot}
									<span class="chip bot">bot</span>
								{:else}
									<span class="faint">—</span>
								{/if}
							</td>
						</tr>
						{#if open}
							<tr class="detail">
								<td colspan="10">
									<div class="detail-body">
										<div><span class="k">User agent</span><span class="v mono">{entry.user_agent ?? '—'}</span></div>
										<div><span class="k">Target</span><span class="v mono">{entry.app_name} · {entry.app_id}</span></div>
									</div>
								</td>
							</tr>
						{/if}
					{:else}
						<tr>
							<td colspan="10" class="none">
								No {onlyFailed ? 'failed ' : ''}login attempts were recorded in the last {days} days.
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{:else if loading}
		<p class="note">Loading login attempts…</p>
	{/if}
</section>

<style>
	.panel {
		padding: 1rem 1.1rem 1.15rem;
		animation: fade-slide 380ms var(--spring) both;
	}

	.toolbar {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: 0.8rem;
		margin-bottom: 0.9rem;
	}

	.field {
		display: flex;
		flex-direction: column;
		gap: 0.3rem;
		font-size: 0.76rem;
		font-weight: 500;
		color: var(--faint);
	}

	.toggle {
		display: inline-flex;
		align-items: center;
		gap: 0.45rem;
		margin-left: auto;
		padding: 0.42rem 0.7rem;
		border: 1px solid var(--edge);
		border-radius: var(--radius-control);
		background: rgba(255, 255, 255, 0.04);
		font-size: 0.84rem;
		color: var(--muted);
		cursor: pointer;
	}

	.toggle input {
		accent-color: var(--accent);
	}

	.summary {
		display: grid;
		grid-template-columns: repeat(4, 1fr);
		gap: 0.75rem;
		margin: 0 0 0.85rem;
		padding: 0.7rem 0;
		border-top: 1px solid rgba(255, 255, 255, 0.06);
		border-bottom: 1px solid rgba(255, 255, 255, 0.06);
	}

	.summary dt {
		color: var(--faint);
		font-size: 0.73rem;
		margin-bottom: 0.15rem;
	}

	.summary dd {
		margin: 0;
		font-family: var(--font-mono);
		font-size: 1.35rem;
		line-height: 1.15;
		color: var(--text);
	}

	.summary dd.bad {
		color: var(--down);
	}

	.summary dd.dim {
		color: var(--muted);
	}

	.meta {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 0.6rem;
		margin: 0 0 0.7rem;
		color: var(--muted);
		font-size: 0.84rem;
	}

	.meta strong {
		color: var(--text);
		font-family: var(--font-mono);
	}

	.meta span {
		display: inline-flex;
		align-items: center;
		gap: 0.4rem;
	}

	table {
		width: 100%;
		min-width: 54rem;
		border-collapse: collapse;
		table-layout: fixed;
		font-size: 0.87rem;
	}

	thead th {
		text-align: left;
		font-weight: 500;
		font-size: 0.76rem;
		color: var(--faint);
		padding: 0.45rem 0.6rem;
		border-bottom: 1px solid var(--edge);
		white-space: nowrap;
	}

	tbody td {
		padding: 0.42rem 0.6rem;
		border-bottom: 1px solid rgba(255, 255, 255, 0.045);
		vertical-align: middle;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	tbody tr {
		transition: background 120ms ease;
	}

	tbody tr:hover {
		background: var(--row-hover);
	}

	tbody tr.open {
		background: rgba(255, 255, 255, 0.055);
	}

	tbody tr:last-child td {
		border-bottom: none;
	}

	.cell {
		overflow: hidden;
		text-overflow: ellipsis;
	}

	.dim {
		color: var(--muted);
	}

	.row-btn {
		display: inline-flex;
		align-items: center;
		gap: 0.4rem;
		background: none;
		border: none;
		padding: 0;
		color: inherit;
		cursor: pointer;
		text-align: left;
		font: inherit;
		width: 100%;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.row-btn:hover {
		color: var(--accent);
	}

	.chev {
		width: 0.42rem;
		height: 0.42rem;
		flex: none;
		margin-right: 0.25rem;
		border-right: 1.5px solid var(--faint);
		border-bottom: 1.5px solid var(--faint);
		transform: rotate(-45deg);
		transition:
			transform 320ms var(--spring),
			border-color 180ms ease;
	}

	tr.open .chev {
		border-color: var(--accent);
		transform: rotate(45deg) translate(-1px, -1px);
	}

	.status {
		font-family: var(--font-mono);
		font-size: 0.78rem;
		padding: 0.08rem 0.4rem;
		border-radius: 6px;
		border: 1px solid transparent;
	}

	.status.ok {
		color: var(--up);
		background: color-mix(in srgb, var(--up) 12%, transparent);
		border-color: color-mix(in srgb, var(--up) 26%, transparent);
	}

	.status.warn {
		color: var(--warn);
		background: color-mix(in srgb, var(--warn) 12%, transparent);
		border-color: color-mix(in srgb, var(--warn) 26%, transparent);
	}

	.status.err {
		color: var(--down);
		background: color-mix(in srgb, var(--down) 12%, transparent);
		border-color: color-mix(in srgb, var(--down) 26%, transparent);
	}

	/* Bots are not an error state, so the chip stays neutral apart from one muted tint. */
	.chip {
		font-family: var(--font-mono);
		font-size: 0.72rem;
		padding: 0.05rem 0.36rem;
		border-radius: 6px;
		border: 1px solid var(--edge);
	}

	.chip.bot {
		color: var(--muted);
		background: rgba(255, 255, 255, 0.06);
	}

	tr.detail td {
		padding: 0 0.6rem 0.6rem;
		background: transparent;
		border-bottom: 1px solid rgba(255, 255, 255, 0.045);
	}

	.detail-body {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(14rem, 1fr));
		gap: 0.55rem 1.2rem;
		padding: 0.65rem 0.8rem;
		border-radius: var(--radius-row);
		background: rgba(0, 0, 0, 0.24);
		border: 1px solid rgba(255, 255, 255, 0.05);
		white-space: normal;
		animation: expand 300ms var(--spring) both;
		transform-origin: top center;
	}

	@keyframes expand {
		from {
			opacity: 0;
			transform: scaleY(0.9) translateY(-4px);
		}
		to {
			opacity: 1;
			transform: none;
		}
	}

	.detail-body .k {
		display: block;
		font-size: 0.72rem;
		color: var(--faint);
		margin-bottom: 0.1rem;
	}

	.detail-body .v {
		display: block;
		font-size: 0.83rem;
		word-break: break-all;
	}

	.none {
		text-align: center;
		color: var(--faint);
		padding: 2rem 0.5rem;
		white-space: normal;
	}

	.busy {
		opacity: 0.55;
		transition: opacity 120ms ease;
	}

	@media (max-width: 640px) {
		.panel {
			padding: 0.85rem 0.8rem 1rem;
		}

		.summary {
			grid-template-columns: repeat(2, 1fr);
		}

		.toggle {
			margin-left: 0;
		}
	}
</style>
