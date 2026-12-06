export function fmtMs(ms: number | null): string {
	if (ms === null || ms === undefined) return '—';
	if (ms >= 10_000) return `${(ms / 1000).toFixed(1)} s`;
	return `${Math.round(ms)} ms`;
}

export function fmtPct(pct: number | null): string {
	if (pct === null || pct === undefined) return '—';
	return `${pct.toFixed(pct >= 99.95 ? 0 : 2)}%`;
}

export function fmtTs(ts: number): string {
	return new Date(ts * 1000).toLocaleString(undefined, {
		year: 'numeric',
		month: 'short',
		day: '2-digit',
		hour: '2-digit',
		minute: '2-digit'
	});
}

export function fmtTsShort(ts: number): string {
	const d = new Date(ts * 1000);
	const pad = (n: number) => String(n).padStart(2, '0');
	return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function fmtCount(n: number): string {
	if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
	if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k`;
	return String(n);
}

export function fmtShare(share: number | null): string {
	if (share === null || share === undefined) return '—';
	return `${Math.round(share * 100)}%`;
}

export function deviceLabel(device: string | null, isBot: boolean): string {
	if (isBot) return 'bot';
	if (!device) return '—';
	return device.charAt(0).toUpperCase() + device.slice(1);
}

export function countryFlag(code: string | null): string {
	if (!code || !/^[a-zA-Z]{2}$/.test(code)) return '';
	const base = 0x1f1e6;
	return [...code.toUpperCase()].map((c) => String.fromCodePoint(base + c.charCodeAt(0) - 65)).join('');
}

export function countryLabel(code: string | null): string {
	const flag = countryFlag(code);
	if (!flag || !code) return '—';
	return `${flag} ${code.toUpperCase()}`;
}

/* Flags need an emoji font that most desktop Linux/Windows installs lack, so tables use the code. */
export function countryCode(code: string | null): string {
	if (!code || !/^[a-zA-Z]{2}$/.test(code)) return '—';
	return code.toUpperCase();
}

export function sparklinePoints(values: number[], width: number, height: number, pad = 2): string {
	const n = values.length;
	if (n === 0) return '';
	if (n === 1) return `${pad},${height - pad}`;
	const max = Math.max(...values);
	const min = Math.min(...values);
	const span = max - min || 1;
	const stepX = (width - pad * 2) / (n - 1);
	return values
		.map((v, i) => {
			const x = pad + i * stepX;
			const y = max === min ? height - pad : pad + (1 - (v - min) / span) * (height - pad * 2);
			return `${x.toFixed(1)},${y.toFixed(1)}`;
		})
		.join(' ');
}
