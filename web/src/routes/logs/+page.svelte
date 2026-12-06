<script lang="ts">
	import { replaceState } from '$app/navigation';
	import { page } from '$app/state';
	import { onMount } from 'svelte';
	import { api, type DevicesReport, type LogsPage, type VisitorsPage } from '$lib/api';
	import { buildLogQuery } from '$lib/logs';
	import { countryCode, deviceLabel, fmtMs, fmtShare, fmtTsShort, fmtTs } from '$lib/format';

	type Tab = 'traffic' | 'requests';
	let tab = $state<Tab>('traffic');
	let openRows = $state<string[]>([]);

	let apps = $state<{ id: string; name: string }[]>([]);
	let selected = $state<string | null>(null);
	let logs = $state<LogsPage | null>(null);
	let loading = $state(false);
	let error = $state<string | null>(null);

	let from = $state('');
	let status = $state('');
	let q = $state('');
	let pageNo = $state(1);

	let visitors = $state<VisitorsPage | null>(null);
	let vLoading = $state(false);
	let vError = $state<string | null>(null);
	let vDays = $state(7);
	let vQ = $state('');
	let vCountry = $state('');
	let vPage = $state(1);
	let expanded = $state<string[]>([]);
	let devices = $state<DevicesReport | null>(null);

	const PAGE_SIZE_FALLBACK = 50;
	const VISITOR_RANGES = [7, 30, 90];

	async function loadApps() {
		try {
			const overview = await api.overview();
			apps = overview.map((a) => ({ id: a.id, name: a.name }));
			const wanted = page.url.searchParams.get('app');
			selected = wanted && apps.some((a) => a.id === wanted) ? wanted : (apps[0]?.id ?? null);
		} catch {
			error = 'Could not load the app list.';
		}
	}

	async function refresh() {
		if (!selected) return;
		loading = true;
		error = null;
		openRows = [];
		try {
			logs = await api.logs(selected, { from, status, q, page: pageNo });
		} catch (err) {
			error = err instanceof Error ? err.message : 'Could not load logs.';
		} finally {
			loading = false;
		}
	}

	async function loadVisitors() {
		vLoading = true;
		vError = null;
		expanded = [];
		try {
			visitors = await api.visitors({ days: vDays, q: vQ, country: vCountry.trim().toUpperCase(), page: vPage });
		} catch (err) {
			vError = err instanceof Error ? err.message : 'Could not load visitors.';
		} finally {
			vLoading = false;
		}
	}

	async function loadDevices() {
		try {
			devices = await api.devices({ days: vDays });
		} catch {
			devices = null;
		}
	}

	function applyVisitorFilters() {
		vPage = 1;
		loadVisitors();
		loadDevices();
	}

	function goVisitors(delta: number) {
		vPage = Math.max(1, vPage + delta);
		loadVisitors();
	}

	function toggleVisitor(ip: string) {
		expanded = expanded.includes(ip) ? expanded.filter((x) => x !== ip) : [...expanded, ip];
	}

	function rowKey(index: number, ts: number) {
		return `${ts}-${index}`;
	}

	function toggleRow(key: string) {
		openRows = openRows.includes(key) ? openRows.filter((k) => k !== key) : [...openRows, key];
	}

	function applyFilters() {
		pageNo = 1;
		if (selected) replaceState(`?app=${selected}`, {});
		refresh();
	}

	function pickApp(id: string) {
		selected = id;
		pageNo = 1;
		logs = null;
		replaceState(`?app=${id}`, {});
		refresh();
	}

	function go(delta: number) {
		pageNo = Math.max(1, pageNo + delta);
		const qs = buildLogQuery({ from, status, q, page: pageNo });
		replaceState(`?app=${selected}${qs ? `&${qs.slice(1)}` : ''}`, {});
		refresh();
	}

	const pageCount = $derived(logs ? Math.max(1, Math.ceil(logs.total / (logs.page_size || PAGE_SIZE_FALLBACK))) : 1);
	const visitorPageCount = $derived(
		visitors ? Math.max(1, Math.ceil(visitors.total / (visitors.page_size || PAGE_SIZE_FALLBACK))) : 1
	);

	onMount(() => {
		loadVisitors();
		loadDevices();
		void (async () => {
			await loadApps();
			refresh();
		})();
	});
</script>

<svelte:head>
	<title>Logs · Vigilix</title>
</svelte:head>

<div class="head">
	<div class="tabs" role="tablist" aria-label="Log views">
		<button
			role="tab"
			id="tab-traffic"
			aria-selected={tab === 'traffic'}
			aria-controls="panel-traffic"
			class:active={tab === 'traffic'}
			onclick={() => (tab = 'traffic')}
		>
			Traffic
		</button>
		<button
			role="tab"
			id="tab-requests"
			aria-selected={tab === 'requests'}
			aria-controls="panel-requests"
			class:active={tab === 'requests'}
			onclick={() => (tab = 'requests')}
		>
			Requests
		</button>
	</div>
</div>

{#if tab === 'traffic'}
	<section class="panel" id="panel-traffic" aria-labelledby="tab-traffic">
		{#if devices}
			<div class="devices">
				<div class="dev-col">
					<h3>Device</h3>
					{#each devices.devices.slice(0, 4) as d (d.device)}
						<div class="dev-row">
							<span class="dev-name">{deviceLabel(d.device, false)}</span>
							<span class="dev-count mono">{d.requests}</span>
							<span class="bar" aria-hidden="true"><span style="width: {Math.round(d.share * 100)}%"></span></span>
							<span class="dev-share mono">{fmtShare(d.share)}</span>
						</div>
					{:else}
						<p class="faint">No device data.</p>
					{/each}
				</div>
				<div class="dev-col">
					<h3>Browser</h3>
					{#each devices.browsers.slice(0, 4) as b (b.browser)}
						<div class="dev-row">
							<span class="dev-name">{b.browser}</span>
							<span class="dev-count mono">{b.requests}</span>
							<span class="bar" aria-hidden="true"><span style="width: {Math.round(b.share * 100)}%"></span></span>
							<span class="dev-share mono">{fmtShare(b.share)}</span>
						</div>
					{:else}
						<p class="faint">No browser data.</p>
					{/each}
				</div>
				<div class="dev-col">
					<h3>OS</h3>
					{#each devices.os.slice(0, 4) as o (o.os)}
						<div class="dev-row">
							<span class="dev-name">{o.os}</span>
							<span class="dev-count mono">{o.requests}</span>
							<span class="bar" aria-hidden="true"><span style="width: {Math.round(o.share * 100)}%"></span></span>
							<span class="dev-share mono">{fmtShare(o.share)}</span>
						</div>
					{:else}
						<p class="faint">No OS data.</p>
					{/each}
				</div>
			</div>
			<p class="dev-total">
				<strong>{devices.requests}</strong> requests · <strong>{devices.humans}</strong> humans ·
				<strong>{devices.bots}</strong> bots
			</p>
		{/if}

		<div class="toolbar">
			<label class="field">
				Range
				<select value={vDays} onchange={(e) => { vDays = Number(e.currentTarget.value); applyVisitorFilters(); }}>
					{#each VISITOR_RANGES as d (d)}
						<option value={d}>{d} days</option>
					{/each}
				</select>
			</label>
			<form
				class="filters"
				onsubmit={(e) => {
					e.preventDefault();
					applyVisitorFilters();
				}}
			>
				<input type="search" bind:value={vQ} placeholder="Search IP" class="ip-in" />
				<input type="text" bind:value={vCountry} placeholder="Country" class="country-in" maxlength="2" aria-label="Country code" />
				<button class="btn tiny" type="submit">Filter</button>
			</form>
		</div>

		{#if vError}
			<p class="note error" role="alert">{vError}</p>
		{:else if visitors}
			<p class="meta">
				<span><strong>{visitors.total}</strong> unique IPs</span>
				<span>
					Page {visitors.page} of {visitorPageCount}
					<button class="btn tiny" onclick={() => goVisitors(-1)} disabled={visitors.page <= 1}>Previous</button>
					<button class="btn tiny" onclick={() => goVisitors(1)} disabled={visitors.page >= visitorPageCount}>Next</button>
				</span>
			</p>

			<div class="tablewrap" class:busy={vLoading}>
				<table class="visitors">
					<colgroup>
						<col style="width: 30%" />
						<col style="width: 12%" />
						<col style="width: 9%" />
						<col style="width: 9%" />
						<col style="width: 20%" />
						<col style="width: 20%" />
					</colgroup>
					<thead>
						<tr>
							<th>IP</th>
							<th>Country</th>
							<th>Hits</th>
							<th>Sites</th>
							<th>First seen</th>
							<th>Last seen</th>
						</tr>
					</thead>
					<tbody>
						{#each visitors.entries as v (v.ip)}
							{@const open = expanded.includes(v.ip)}
							<tr class:open>
								<td>
									<button
										type="button"
										class="row-btn"
										aria-expanded={open}
										onclick={() => toggleVisitor(v.ip)}
										title={open ? 'Hide sites this IP touched' : 'Show sites this IP touched'}
									>
										<span class="chev" aria-hidden="true"></span>
										<span class="mono">{v.ip}</span>
										{#if v.is_bot}<span class="chip bot">bot</span>{/if}
									</button>
								</td>
								<td class="mono">{countryCode(v.country)}</td>
								<td class="mono num">{v.hits}</td>
								<td class="mono num">{v.app_count}</td>
								<td class="mono dim" title={fmtTs(v.first_seen)}>{fmtTsShort(v.first_seen)}</td>
								<td class="mono dim" title={fmtTs(v.last_seen)}>{fmtTsShort(v.last_seen)}</td>
							</tr>
							{#if open}
								<tr class="detail">
									<td colspan="6">
										<div class="detail-body">
											{#if v.apps.length}
												<ul class="sites">
													{#each v.apps as a (a.id)}
														<li><span class="site-name">{a.name}</span><span class="site-hits mono">{a.hits}</span></li>
													{/each}
												</ul>
											{:else}
												<span class="faint">No sites recorded.</span>
											{/if}
											<p class="ua-line">Hits {v.hits} · bots {v.bots}</p>
											{#if v.user_agent}
												<p class="ua-line" title={v.user_agent}>{v.user_agent}</p>
											{/if}
										</div>
									</td>
								</tr>
							{/if}
						{:else}
							<tr><td colspan="6" class="none">No visitors match these filters.</td></tr>
						{/each}
					</tbody>
				</table>
			</div>
		{:else if vLoading}
			<p class="note">Loading visitors…</p>
		{/if}
	</section>
{:else}
	<section class="panel" id="panel-requests" aria-labelledby="tab-requests">
		<div class="toolbar">
			<label class="field">
				App
				<select value={selected ?? ''} onchange={(e) => pickApp(e.currentTarget.value)}>
					{#each apps as app (app.id)}
						<option value={app.id}>{app.name}</option>
					{/each}
				</select>
			</label>
			<form class="filters" onsubmit={(e) => { e.preventDefault(); applyFilters(); }}>
				<input type="date" bind:value={from} title="Show requests from this date" onchange={applyFilters} />
				<input type="text" bind:value={status} placeholder="Status" class="status-in" onchange={applyFilters} aria-label="Status code" />
				<input type="search" bind:value={q} placeholder="Search path, IP or agent" class="q-in" />
				<button class="btn tiny" type="submit">Search</button>
			</form>
		</div>

		{#if error}
			<p class="note error" role="alert">{error}</p>
		{:else if !selected}
			<p class="note">No applications found. Once Vigilix discovers apps on Coolify, their request logs appear here.</p>
		{:else if logs}
			<p class="meta">
				<span><strong>{logs.total}</strong> requests</span>
				<span>
					Page {logs.page} of {pageCount}
					<button class="btn tiny" onclick={() => go(-1)} disabled={logs.page <= 1}>Previous</button>
					<button class="btn tiny" onclick={() => go(1)} disabled={logs.page >= pageCount}>Next</button>
				</span>
			</p>

			<div class="tablewrap" class:busy={loading}>
				<table class="requests">
					<colgroup>
						<col style="width: 13%" />
						<col style="width: 7%" />
						<col style="width: 40%" />
						<col style="width: 8%" />
						<col style="width: 10%" />
						<col style="width: 10%" />
						<col style="width: 12%" />
					</colgroup>
					<thead>
						<tr>
							<th>Time</th>
							<th>Method</th>
							<th>Path</th>
							<th>Status</th>
							<th>Device</th>
							<th>Duration</th>
							<th>Country</th>
						</tr>
					</thead>
					<tbody>
						{#each logs.entries as entry, i (`${entry.ts}-${i}`)}
							{@const key = rowKey(i, entry.ts)}
							{@const open = openRows.includes(key)}
							<tr class:open>
								<td class="mono dim" title={fmtTs(entry.ts)}>
									<button
										type="button"
										class="row-btn time-btn"
										aria-expanded={open}
										onclick={() => toggleRow(key)}
										title="Show request details"
									>
										<span class="chev" aria-hidden="true"></span>
										{fmtTsShort(entry.ts)}
									</button>
								</td>
								<td class="mono">{entry.method ?? '—'}</td>
								<td class="mono cell" title={entry.path ?? ''}>{entry.path ?? '—'}</td>
								<td>
									{#if entry.status !== null}
										<span class="status {entry.status < 400 ? 'ok' : entry.status < 500 ? 'warn' : 'err'}">{entry.status}</span>
									{:else}—{/if}
								</td>
								<td>
									{#if entry.is_bot}
										<span class="chip bot">bot</span>
									{:else}
										<span class="dev">{deviceLabel(entry.device, false)}</span>
									{/if}
								</td>
								<td class="mono num">{fmtMs(entry.response_ms)}</td>
								<td class="mono">{countryCode(entry.country)}</td>
							</tr>
							{#if open}
								<tr class="detail">
									<td colspan="7">
										<div class="detail-body req">
											<div><span class="k">IP</span><span class="v mono">{entry.ip ?? '—'}</span></div>
											<div><span class="k">Path</span><span class="v mono">{entry.path ?? '—'}</span></div>
											<div><span class="k">Device</span><span class="v mono">{deviceLabel(entry.device, false)}</span></div>
											<div><span class="k">Browser</span><span class="v mono">{entry.browser ?? '—'}</span></div>
											<div><span class="k">OS</span><span class="v mono">{entry.os ?? '—'}</span></div>
											<div class="wide"><span class="k">User agent</span><span class="v mono">{entry.user_agent ?? '—'}</span></div>
										</div>
									</td>
								</tr>
							{/if}
						{:else}
							<tr><td colspan="7" class="none">No requests match these filters.</td></tr>
						{/each}
					</tbody>
				</table>
			</div>
		{:else if loading}
			<p class="note">Loading…</p>
		{/if}
	</section>
{/if}

<style>
	.head {
		display: flex;
		align-items: center;
		gap: 1rem;
		margin-bottom: 1rem;
		animation: fade-slide 300ms var(--spring) both;
	}

	.tabs {
		display: inline-flex;
		gap: 0.15rem;
		padding: 0.18rem;
		border-radius: 12px;
		background: rgba(0, 0, 0, 0.25);
		border: 1px solid var(--edge);
	}

	.tabs button {
		background: none;
		border: none;
		cursor: pointer;
		color: var(--muted);
		padding: 0.38rem 1.05rem;
		border-radius: 10px;
		font-size: 0.92rem;
		font-weight: 500;
		transition:
			color 160ms ease,
			background 160ms ease,
			transform 260ms var(--spring);
	}

	.tabs button:active {
		transform: scale(0.96);
	}

	.tabs button:hover {
		color: var(--text);
		background: var(--glass-2);
	}

	.tabs button.active {
		color: var(--text);
		background: var(--glass-3);
		box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.14);
	}

	.panel {
		padding: 1rem 1.1rem 1.15rem;
		animation: fade-slide 380ms var(--spring) both;
		animation-delay: 50ms;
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

	.filters {
		display: flex;
		flex-wrap: wrap;
		gap: 0.5rem;
		align-items: center;
		flex: 1;
	}

	.ip-in {
		flex: 1;
		min-width: 9rem;
		max-width: 16rem;
	}

	.country-in {
		width: 7.5rem;
		text-transform: uppercase;
	}

	.status-in {
		width: 6.5rem;
	}

	.q-in {
		flex: 1;
		min-width: 10rem;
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
		border-collapse: collapse;
		font-size: 0.87rem;
	}

	table.visitors {
		min-width: 40rem;
	}

	table.requests {
		min-width: 48rem;
	}

	.devices {
		display: grid;
		grid-template-columns: repeat(3, 1fr);
		gap: 1rem 1.4rem;
		padding: 0 0 0.9rem;
		margin-bottom: 0.9rem;
		border-bottom: 1px solid rgba(255, 255, 255, 0.06);
	}

	.dev-col h3 {
		margin: 0 0 0.45rem;
		font-size: 0.74rem;
		font-weight: 500;
		color: var(--faint);
	}

	.dev-row {
		display: grid;
		grid-template-columns: 1fr auto 3.4rem 2.4rem;
		align-items: center;
		gap: 0.5rem;
		font-size: 0.8rem;
		padding: 0.1rem 0;
	}

	.dev-name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		color: var(--muted);
	}

	.dev-count,
	.dev-share {
		color: var(--faint);
		font-size: 0.75rem;
	}

	.dev-share {
		text-align: right;
	}

	.bar {
		display: block;
		height: 4px;
		border-radius: 2px;
		background: rgba(255, 255, 255, 0.07);
		overflow: hidden;
	}

	.bar > span {
		display: block;
		height: 100%;
		border-radius: 2px;
		background: color-mix(in srgb, var(--accent) 62%, transparent);
		transition: width 420ms var(--spring);
	}

	.dev-total {
		margin: -0.3rem 0 0.85rem;
		color: var(--faint);
		font-size: 0.78rem;
	}

	.dev-total strong {
		color: var(--muted);
		font-family: var(--font-mono);
		font-weight: 500;
	}

	/* Bots are not an error, so the chip stays neutral instead of borrowing a status colour. */
	.chip {
		font-family: var(--font-mono);
		font-size: 0.72rem;
		padding: 0.05rem 0.36rem;
		border-radius: 6px;
		border: 1px solid var(--edge);
		color: var(--muted);
		background: rgba(255, 255, 255, 0.06);
	}

	.chip.bot {
		flex: none;
	}

	.dev {
		color: var(--muted);
		font-size: 0.82rem;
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
		max-width: 0;
	}

	.dim {
		color: var(--muted);
	}

	.num {
		text-align: right;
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

	/* CSS-drawn chevron: no glyph dependency, and it rotates with spring easing. */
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

	tr.detail td {
		padding: 0 0.6rem 0.6rem;
		background: transparent;
		border-bottom: 1px solid rgba(255, 255, 255, 0.045);
	}

	.detail-body {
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

	.detail-body.req {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(14rem, 1fr));
		gap: 0.55rem 1.2rem;
	}

	.detail-body.req .wide {
		grid-column: 1 / -1;
	}

	.detail-body.req .k {
		display: block;
		font-size: 0.72rem;
		color: var(--faint);
		margin-bottom: 0.1rem;
	}

	.detail-body.req .v {
		display: block;
		font-size: 0.83rem;
		word-break: break-all;
	}

	.sites {
		list-style: none;
		display: flex;
		flex-wrap: wrap;
		gap: 0.4rem;
		margin: 0;
		padding: 0;
	}

	.sites li {
		display: inline-flex;
		align-items: center;
		gap: 0.5rem;
		padding: 0.2rem 0.55rem;
		border-radius: 8px;
		background: rgba(255, 255, 255, 0.055);
		border: 1px solid rgba(255, 255, 255, 0.06);
		font-size: 0.82rem;
	}

	.site-hits {
		color: var(--accent);
	}

	.ua-line {
		margin: 0.55rem 0 0;
		font-size: 0.76rem;
		color: var(--faint);
		font-family: var(--font-mono);
		word-break: break-all;
	}

	.none {
		text-align: center;
		color: var(--faint);
		padding: 2rem 0.5rem;
	}

	.busy {
		opacity: 0.55;
		transition: opacity 120ms ease;
	}

	@media (max-width: 640px) {
		.panel {
			padding: 0.85rem 0.8rem 1rem;
		}

		.devices {
			grid-template-columns: 1fr;
			gap: 0.8rem;
		}

		.toolbar {
			gap: 0.55rem;
		}

		.filters {
			width: 100%;
		}
	}
</style>
