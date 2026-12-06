<script lang="ts">
	import type { AppStatus } from '$lib/api';

	let { status, label = true }: { status: AppStatus; label?: boolean } = $props();

	const names: Record<AppStatus, string> = {
		up: 'Up',
		down: 'Down',
		unknown: 'No data'
	};
</script>

<span class="beacon {status}">
	<span class="dot" aria-hidden="true"></span>
	{#if label}<span class="name">{names[status]}</span>{/if}
</span>

<style>
	.beacon {
		display: inline-flex;
		align-items: center;
		gap: 0.45rem;
		font-size: 0.85rem;
		font-weight: 500;
	}
	.dot {
		width: 9px;
		height: 9px;
		border-radius: 50%;
		flex: none;
	}
	.up .dot {
		background: var(--up);
		box-shadow: 0 0 0 3px color-mix(in srgb, var(--up) 18%, transparent);
	}
	.down .dot {
		background: var(--down);
		box-shadow: 0 0 0 3px color-mix(in srgb, var(--down) 18%, transparent);
	}
	.unknown .dot {
		background: var(--unknown);
		box-shadow: 0 0 0 3px color-mix(in srgb, var(--unknown) 14%, transparent);
	}
	.down .name {
		color: var(--down);
	}
	.unknown .name {
		color: var(--muted);
	}
</style>
