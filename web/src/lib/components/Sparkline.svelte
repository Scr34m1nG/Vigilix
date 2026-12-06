<script lang="ts">
	import { sparklinePoints } from '$lib/format';

	let {
		values,
		width = 160,
		height = 34,
		color = 'var(--accent)'
	}: { values: number[]; width?: number; height?: number; color?: string } = $props();
</script>

<svg
	viewBox="0 0 {width} {height}"
	{width}
	{height}
	role="img"
	aria-label="Visitors per calendar day, last 7 days"
	preserveAspectRatio="none"
>
	<polyline points={sparklinePoints(values, width, height)} fill="none" stroke={color} stroke-width="1.5" />
</svg>

<style>
	svg {
		display: block;
		width: 100%;
		height: auto;
		max-height: 34px;
	}
	polyline {
		vector-effect: non-scaling-stroke;
	}
</style>
