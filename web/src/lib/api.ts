export type AppStatus = 'up' | 'down' | 'unknown';

export interface OverviewApp {
	id: string;
	name: string;
	url: string;
	enabled: boolean;
	status: AppStatus;
	response_ms: number | null;
	uptime_24h: number | null;
	uptime_7d: number | null;
	last_error: { ts: number; message: string } | null;
	visitors_7d: number[];
}

export interface LogEntry {
	ts: number;
	method: string | null;
	path: string | null;
	status: number | null;
	ip: string | null;
	country: string | null;
	user_agent: string | null;
	response_ms: number | null;
}

export interface LogsPage {
	total: number;
	page: number;
	page_size: number;
	entries: LogEntry[];
}

export interface VisitorApp {
	id: string;
	name: string;
	hits: number;
}

export interface VisitorEntry {
	ip: string;
	country: string | null;
	hits: number;
	app_count: number;
	apps: VisitorApp[];
	first_seen: number;
	last_seen: number;
	user_agent: string | null;
}

export interface VisitorsPage {
	total: number;
	page: number;
	page_size: number;
	entries: VisitorEntry[];
}

export interface QueryResult {
	columns: string[];
	rows: unknown[][];
	row_count: number;
	truncated: boolean;
}

export interface ApiError {
	error: string;
}

export class HttpError extends Error {
	constructor(
		public status: number,
		message: string
	) {
		super(message);
	}
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
	const res = await fetch(path, { headers: { 'content-type': 'application/json' }, ...init });
	if (res.status === 401) {
		window.location.href = '/login';
		throw new HttpError(401, 'Not signed in');
	}
	const body = await res.json().catch(() => ({}));
	if (!res.ok) {
		const message = typeof (body as ApiError).error === 'string' ? (body as ApiError).error : `Request failed (${res.status})`;
		throw new HttpError(res.status, message);
	}
	return body as T;
}

export const api = {
	login: (username: string, password: string) =>
		request<unknown>('/api/login', { method: 'POST', body: JSON.stringify({ username, password }) }),
	logout: () => request<unknown>('/api/logout', { method: 'POST' }),
	overview: () => request<OverviewApp[]>('/api/overview'),
	toggleApp: (id: string) => request<{ enabled: boolean }>(`/api/apps/${id}/toggle`, { method: 'POST' }),
	logs: (id: string, params: { from?: string; status?: string; q?: string; page?: number }) => {
		const search = new URLSearchParams();
		if (params.from) search.set('from', params.from);
		if (params.status) search.set('status', params.status);
		if (params.q) search.set('q', params.q);
		if (params.page) search.set('page', String(params.page));
		const qs = search.toString();
		return request<LogsPage>(`/api/apps/${id}/logs${qs ? `?${qs}` : ''}`);
	},
	visitors: (params: { days?: number; q?: string; country?: string; page?: number }) => {
		const search = new URLSearchParams();
		if (params.days) search.set('days', String(params.days));
		if (params.q) search.set('q', params.q);
		if (params.country) search.set('country', params.country);
		if (params.page) search.set('page', String(params.page));
		const qs = search.toString();
		return request<VisitorsPage>(`/api/visitors${qs ? `?${qs}` : ''}`);
	},
	query: (sql: string) => request<QueryResult>('/api/query', { method: 'POST', body: JSON.stringify({ sql }) })
};
