<script lang="ts">
	import { replaceState } from '$app/navigation';
	import { page } from '$app/state';
	import { api, type LogsPage } from '$lib/api';
	import { buildLogQuery } from '$lib/logs';
	import { fmtMs, fmtTsShort, fmtTs } from '$lib/format';

	let apps = $state<{ id: string; name: string }[]>([]);
	let selected = $state<string | null>(null);
	let logs = $state<LogsPage | null>(null);
	let loading = $state(false);
	let error = $state<string | null>(null);

	let from = $state('');
	let status = $state('');
	let q = $state('');
	let pageNo = $state(1);

	const PAGE_SIZE_FALLBACK = 50;

	async function loadApps() {
		try {
			const overview = await api.overview();
			apps = overview.map((a) => ({ id: a.id, name: a.name }));
			const wanted = page.url.searchParams.get('app');
			selected = wanted && apps.some((a) => a.id === wanted) ? wanted : (apps[0]?.id ?? null);
			await loadLogs();
		} catch {
			error = 'Could not load the app list.';
		}
	}

	async function loadLogs() {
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

	function applyFilters() {
		pageNo = 1;
		if (selected) replaceState(`?app=${selected}`, {});
		loadLogs();
	}

	function pickApp(id: string) {
		selected = id;
		pageNo = 1;
		logs = null;
		replaceState(`?app=${id}`, {});
		loadLogs();
	}

	function go(delta: number) {
		pageNo = Math.max(1, pageNo + delta);
		const qs = buildLogQuery({ from, status, q, page: pageNo });
		replaceState(`?app=${selected}${qs ? `&${qs.slice(1)}` : ''}`, {});
		loadLogs();
	}

	const pageCount = $derived(logs ? Math.max(1, Math.ceil(logs.total / (logs.page_size || PAGE_SIZE_FALLBACK))) : 1);

	$effect(() => {
		loadApps();
	});
</script>

<svelte:head>
	<title>Request logs · Vigilix</title>
</svelte:head>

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
				<col style="width: 15%" />
				<col style="width: 9%" />
				<col style="width: 20%" />
				<col style="width: 7%" />
				<col style="width: 9%" />
				<col style="width: 16%" />
				<col style="width: 24%" />
			</colgroup>
			<thead>
				<tr>
					<th>Time</th>
					<th>Method</th>
					<th>Path</th>
					<th>Status</th>
					<th>Duration</th>
					<th>IP</th>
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
						<td class="mono cell ua" title={entry.user_agent ?? ''}>{entry.user_agent ?? '—'}</td>
					</tr>
				{:else}
					<tr><td colspan="7" class="none">No requests match these filters.</td></tr>
				{/each}
			</tbody>
		</table>
	</div>
{/if}

<style>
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
