<script lang="ts">
	import { replaceState } from '$app/navigation';
	import { page } from '$app/state';
	import { onMount } from 'svelte';
	import { api, type LogsPage, type VisitorsPage } from '$lib/api';
	import { buildLogQuery } from '$lib/logs';
	import { countryLabel, fmtMs, fmtTsShort, fmtTs } from '$lib/format';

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
		try {
			visitors = await api.visitors({ days: vDays, q: vQ, country: vCountry.trim().toUpperCase(), page: vPage });
		} catch (err) {
			vError = err instanceof Error ? err.message : 'Could not load visitors.';
		} finally {
			vLoading = false;
		}
	}

	function applyVisitorFilters() {
		vPage = 1;
		loadVisitors();
	}

	function goVisitors(delta: number) {
		vPage = Math.max(1, vPage + delta);
		loadVisitors();
	}

	function toggleVisitor(ip: string) {
		expanded = expanded.includes(ip) ? expanded.filter((x) => x !== ip) : [...expanded, ip];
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
		void (async () => {
			await loadApps();
			refresh();
		})();
	});
</script>

<svelte:head>
	<title>Request logs · Vigilix</title>
</svelte:head>

<section class="panel">
	<header class="panel-head">
		<h2>Visitors</h2>
		<form class="filters" onsubmit={(e) => { e.preventDefault(); applyVisitorFilters(); }}>
			<label class="range">
				Range
				<select value={vDays} onchange={(e) => { vDays = Number(e.currentTarget.value); applyVisitorFilters(); }}>
					{#each VISITOR_RANGES as d (d)}
						<option value={d}>{d} days</option>
					{/each}
				</select>
			</label>
			<input type="search" bind:value={vQ} placeholder="Search IP" class="ip-in" />
			<input type="text" bind:value={vCountry} placeholder="Country, e.g. ID" class="country-in" maxlength="2" />
			<button class="btn" type="submit">Filter</button>
		</form>
	</header>

	{#if vError}
		<p class="note error" role="alert">{vError}</p>
	{:else if !visitors && vLoading}
		<p class="note">Loading visitors…</p>
	{:else if visitors}
		<div class="meta">
			<span>{visitors.total} unique IPs</span>
			<span>
				Page {visitors.page}
				<button class="btn tiny" onclick={() => goVisitors(-1)} disabled={visitors.page <= 1}>Previous</button>
				<button class="btn tiny" onclick={() => goVisitors(1)} disabled={visitors.page >= visitorPageCount}>Next</button>
			</span>
		</div>
		<div class="tablewrap">
			<table class="visitors">
				<colgroup>
					<col style="width: 30%" />
					<col style="width: 14%" />
					<col style="width: 8%" />
					<col style="width: 8%" />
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
									class="ip-btn"
									aria-expanded={open}
									onclick={() => toggleVisitor(v.ip)}
									title={open ? 'Hide sites this IP touched' : 'Show sites this IP touched'}
								>
									<span class="chev" aria-hidden="true">{open ? '▾' : '▸'}</span>
									<span class="mono">{v.ip}</span>
								</button>
							</td>
							<td class="mono">{countryLabel(v.country)}</td>
							<td class="mono">{v.hits}</td>
							<td class="mono">{v.app_count}</td>
							<td class="mono" title={fmtTs(v.first_seen)}>{fmtTsShort(v.first_seen)}</td>
							<td class="mono" title={fmtTs(v.last_seen)}>{fmtTsShort(v.last_seen)}</td>
						</tr>
						{#if open}
							<tr class="detail">
								<td colspan="6">
									{#if v.apps.length}
										<ul class="sites">
											{#each v.apps as a (a.id)}
												<li><span class="site-name">{a.name}</span><span class="site-hits">{a.hits}</span></li>
											{/each}
										</ul>
									{:else}
										<span class="faint">No sites recorded.</span>
									{/if}
									{#if v.user_agent}
										<p class="ua-line" title={v.user_agent}>{v.user_agent}</p>
									{/if}
								</td>
							</tr>
						{/if}
					{:else}
						<tr><td colspan="6" class="none">No visitors match these filters.</td></tr>
					{/each}
				</tbody>
			</table>
		</div>
	{/if}
</section>

<section class="panel">
	<h2>Request log</h2>
	<div class="topbar">
		<label class="picker">
			App
			<select value={selected ?? ''} onchange={(e) => pickApp(e.currentTarget.value)}>
				{#each apps as app (app.id)}
					<option value={app.id}>{app.name}</option>
				{/each}
			</select>
		</label>
		<form class="filters" onsubmit={(e) => { e.preventDefault(); applyFilters(); }}>
			<input type="date" bind:value={from} title="Show requests from this date" onchange={applyFilters} />
			<input type="text" bind:value={status} placeholder="Status, e.g. 500" class="status-in" onchange={applyFilters} />
			<input type="search" bind:value={q} placeholder="Search path, IP or user agent" class="q-in" />
			<button class="btn" type="submit">Search</button>
		</form>
	</div>

	{#if error}
		<p class="note error" role="alert">{error}</p>
	{:else if !selected}
		<p class="note">No applications found. Once Vigilix discovers apps on Coolify, their request logs appear here.</p>
	{:else if !logs && loading}
		<p class="note">Loading…</p>
	{:else if logs}
		<div class="meta">
			<span>{logs.total} requests</span>
			<span>
				Page {logs.page}
				<button class="btn tiny" onclick={() => go(-1)} disabled={logs.page <= 1}>Previous</button>
				<button class="btn tiny" onclick={() => go(1)} disabled={logs.page >= pageCount}>Next</button>
			</span>
		</div>
		<div class="tablewrap">
			<table>
				<colgroup>
					<col style="width: 14%" />
					<col style="width: 8%" />
					<col style="width: 18%" />
					<col style="width: 7%" />
					<col style="width: 9%" />
					<col style="width: 9%" />
					<col style="width: 14%" />
					<col style="width: 21%" />
				</colgroup>
				<thead>
					<tr>
						<th>Time</th>
						<th>Method</th>
						<th>Path</th>
						<th>Status</th>
						<th>Duration</th>
						<th>IP</th>
						<th>Country</th>
						<th>User agent</th>
					</tr>
				</thead>
				<tbody>
					{#each logs.entries as entry, i (`${entry.ts}-${i}`)}
						<tr>
							<td class="mono" title={fmtTs(entry.ts)}>{fmtTsShort(entry.ts)}</td>
							<td class="mono">{entry.method ?? '—'}</td>
							<td class="mono cell" title={entry.path ?? ''}>{entry.path ?? '—'}</td>
							<td>
								{#if entry.status !== null}
									<span class="status {entry.status < 400 ? 'ok' : entry.status < 500 ? 'warn' : 'err'}">{entry.status}</span>
								{:else}—{/if}
							</td>
							<td class="mono">{fmtMs(entry.response_ms)}</td>
							<td class="mono cell" title={entry.ip ?? ''}>{entry.ip ?? '—'}</td>
							<td class="mono">{countryLabel(entry.country)}</td>
							<td class="mono cell ua" title={entry.user_agent ?? ''}>{entry.user_agent ?? '—'}</td>
						</tr>
					{:else}
						<tr><td colspan="8" class="none">No requests match these filters.</td></tr>
					{/each}
				</tbody>
			</table>
		</div>
	{/if}
</section>

<style>
	.panel {
		margin-bottom: 2rem;
	}
	.panel h2 {
		margin: 0;
		font-size: 0.8rem;
		font-weight: 600;
		letter-spacing: 0.1em;
		text-transform: uppercase;
		color: var(--muted);
	}
	.panel-head {
		display: flex;
		flex-wrap: wrap;
		gap: 1rem;
		align-items: flex-end;
		justify-content: space-between;
		margin-bottom: 1rem;
	}
	.panel-head .filters {
		flex: 1;
	}
	.panel > h2 {
		margin-bottom: 1rem;
	}
	.range {
		display: flex;
		flex-direction: column;
		gap: 0.35rem;
		font-size: 0.8rem;
		font-weight: 500;
		color: var(--muted);
	}
	.ip-in {
		flex: 1;
		min-width: 11rem;
		max-width: 18rem;
	}
	.country-in {
		width: 10rem;
		text-transform: uppercase;
	}
	.visitors {
		min-width: 44rem;
	}
	.ip-btn {
		display: inline-flex;
		align-items: center;
		gap: 0.45rem;
		background: none;
		border: none;
		padding: 0;
		cursor: pointer;
		text-align: left;
		color: var(--text);
	}
	.ip-btn:hover .mono {
		color: var(--accent);
	}
	.chev {
		color: var(--faint);
		width: 0.75rem;
		flex: none;
	}
	tr.open td {
		border-bottom-color: transparent;
	}
	.detail td {
		background: var(--bg);
		padding: 0.6rem 0.75rem 0.8rem 2.2rem;
	}
	.sites {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-wrap: wrap;
		gap: 0.4rem;
	}
	.sites li {
		display: inline-flex;
		align-items: baseline;
		gap: 0.5rem;
		border: 1px solid var(--border-soft);
		border-radius: var(--radius);
		padding: 0.2rem 0.6rem;
		font-size: 0.82rem;
	}
	.site-name {
		color: var(--text);
	}
	.site-hits {
		font-family: var(--font-mono);
		color: var(--muted);
		font-size: 0.78rem;
	}
	.faint {
		color: var(--faint);
		font-size: 0.85rem;
	}
	.ua-line {
		margin: 0.55rem 0 0;
		color: var(--faint);
		font-family: var(--font-mono);
		font-size: 0.75rem;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.topbar {
		display: flex;
		flex-wrap: wrap;
		gap: 1rem;
		align-items: flex-end;
		margin-bottom: 1.25rem;
	}
	.picker {
		display: flex;
		flex-direction: column;
		gap: 0.35rem;
		font-size: 0.85rem;
		font-weight: 500;
	}
	.picker select {
		min-width: 14rem;
	}
	.filters {
		display: flex;
		flex-wrap: wrap;
		gap: 0.5rem;
		flex: 1;
		justify-content: flex-end;
	}
	.q-in {
		flex: 1;
		min-width: 12rem;
		max-width: 22rem;
	}
	.status-in {
		width: 9.5rem;
	}
	.meta {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: 1rem;
		margin-bottom: 0.6rem;
		color: var(--muted);
		font-family: var(--font-mono);
		font-size: 0.83rem;
	}
	.meta span {
		display: flex;
		gap: 0.4rem;
		align-items: center;
	}
	.tiny {
		padding: 0.2rem 0.6rem;
		font-size: 0.8rem;
	}
	.tablewrap {
		border: 1px solid var(--border);
		border-radius: var(--radius);
		overflow-x: auto;
	}
	table {
		width: 100%;
		min-width: 52rem;
		table-layout: fixed;
		border-collapse: collapse;
		font-size: 0.86rem;
	}
	th {
		text-align: left;
		padding: 0.55rem 0.75rem;
		color: var(--muted);
		font-weight: 500;
		border-bottom: 1px solid var(--border);
		background: var(--surface);
		white-space: nowrap;
	}
	td {
		padding: 0.45rem 0.75rem;
		border-bottom: 1px solid var(--border-soft);
		vertical-align: top;
	}
	tbody tr:last-child td {
		border-bottom: none;
	}
	.mono {
		font-family: var(--font-mono);
		font-size: 0.8rem;
		white-space: nowrap;
	}
	.cell {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.ua {
		color: var(--muted);
	}
	.status.ok {
		color: var(--up);
	}
	.status.warn {
		color: var(--warn);
	}
	.status.err {
		color: var(--down);
	}
	.none {
		text-align: center;
		color: var(--muted);
		padding: 2rem;
	}
	.note {
		color: var(--muted);
	}
	.error {
		color: var(--down);
	}
</style>
