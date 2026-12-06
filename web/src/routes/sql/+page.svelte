<script lang="ts">
	import { api, HttpError, type QueryResult } from '$lib/api';

	let sql = $state('');
	let result = $state<QueryResult | null>(null);
	let error = $state<string | null>(null);
	let busy = $state(false);
	let elapsedMs = $state<number | null>(null);

	async function run() {
		const trimmed = sql.trim();
		if (!trimmed || busy) return;
		busy = true;
		error = null;
		result = null;
		elapsedMs = null;
		const started = performance.now();
		try {
			result = await api.query(trimmed);
			elapsedMs = performance.now() - started;
		} catch (err) {
			error = err instanceof HttpError ? err.message : 'Could not reach the server.';
		} finally {
			busy = false;
		}
	}

	function onKeydown(e: KeyboardEvent) {
		if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') run();
	}
</script>

<svelte:head>
	<title>SQL · Vigilix</title>
</svelte:head>

<p class="ro-note">
	Read-only. Queries run against a read-only database connection — inserts, updates and deletes are
	rejected.
</p>

<div class="editor panel">
	<textarea
		bind:value={sql}
		onkeydown={onKeydown}
		rows="5"
		spellcheck="false"
		placeholder="select name, url from apps limit 20"
		aria-label="SQL query"
	></textarea>
	<div class="runbar">
		<span class="hint">Ctrl + Enter to run</span>
		<button class="btn btn-primary" onclick={run} disabled={busy || !sql.trim()}>
			{busy ? 'Running…' : 'Run'}
		</button>
	</div>
</div>

{#if error}
	<p class="query-error" role="alert">{error}</p>
{:else if result}
	<p class="meta">
		{result.row_count} rows{elapsedMs !== null ? ` · ${Math.round(elapsedMs)} ms` : ''}{result.truncated
			? ' · truncated to the result limit'
			: ''}
	</p>
	{#if result.rows.length === 0}
		<p class="note">The query returned no rows.</p>
	{:else}
		<div class="tablewrap">
			<table>
				<thead>
					<tr>
						{#each result.columns as col (col)}
							<th scope="col">{col}</th>
						{/each}
					</tr>
				</thead>
				<tbody>
					{#each result.rows as row, i (i)}
						<tr>
							{#each row as cell, j (j)}
								<td class="mono">{cell === null ? 'null' : String(cell)}</td>
							{/each}
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{/if}
{/if}

<style>
	.ro-note {
		margin: 0 0 1rem;
		padding: 0.5rem 0.85rem;
		border: 1px solid color-mix(in srgb, var(--warn) 30%, var(--edge));
		border-radius: var(--radius-control);
		background: color-mix(in srgb, var(--warn) 8%, transparent);
		color: var(--warn);
		font-size: 0.86rem;
		max-width: 46rem;
	}

	.editor {
		display: flex;
		flex-direction: column;
		gap: 0.65rem;
		padding: 0.9rem;
		margin-bottom: 1.25rem;
	}

	textarea {
		font-family: var(--font-mono);
		font-size: 0.9rem;
		resize: vertical;
		min-height: 7rem;
		padding: 0.8rem 1rem;
		line-height: 1.55;
		background: rgba(0, 0, 0, 0.28);
		border-color: rgba(255, 255, 255, 0.07);
	}

	.runbar {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 1rem;
	}

	.hint {
		color: var(--faint);
		font-size: 0.79rem;
	}

	.meta {
		margin: 0 0 0.6rem;
		color: var(--muted);
		font-family: var(--font-mono);
		font-size: 0.83rem;
	}

	.query-error {
		margin: 0 0 1rem;
		padding: 0.55rem 0.85rem;
		border: 1px solid color-mix(in srgb, var(--down) 45%, var(--edge));
		border-radius: var(--radius-control);
		background: color-mix(in srgb, var(--down) 11%, transparent);
		color: var(--down);
		font-family: var(--font-mono);
		font-size: 0.85rem;
		white-space: pre-wrap;
	}

	.tablewrap {
		border: 1px solid var(--edge);
		border-radius: var(--radius-panel);
		background: var(--glass-1);
		overflow: auto;
		max-height: 60vh;
		backdrop-filter: blur(var(--blur));
		-webkit-backdrop-filter: blur(var(--blur));
	}

	table {
		width: 100%;
		border-collapse: collapse;
		font-size: 0.86rem;
	}

	th {
		text-align: left;
		padding: 0.55rem 0.75rem;
		border-bottom: 1px solid var(--edge);
		background: rgba(12, 17, 24, 0.92);
		font-weight: 500;
		color: var(--muted);
		font-family: var(--font-mono);
		font-size: 0.79rem;
		position: sticky;
		top: 0;
		backdrop-filter: blur(8px);
	}

	td {
		padding: 0.4rem 0.75rem;
		border-bottom: 1px solid rgba(255, 255, 255, 0.045);
	}

	tbody tr:hover {
		background: var(--row-hover);
	}

	.mono {
		font-family: var(--font-mono);
		font-size: 0.8rem;
		white-space: pre-wrap;
		word-break: break-word;
	}
</style>
