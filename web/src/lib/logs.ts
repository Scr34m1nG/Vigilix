export interface LogFilters {
	from: string;
	status: string;
	q: string;
	page: number;
}

export function buildLogQuery(f: LogFilters): string {
	const p = new URLSearchParams();
	if (f.from) p.set('from', f.from);
	if (f.status) p.set('status', f.status);
	if (f.q) p.set('q', f.q);
	if (f.page > 1) p.set('page', String(f.page));
	const qs = p.toString();
	return qs ? `?${qs}` : '';
}
