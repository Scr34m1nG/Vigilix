import { describe, expect, it } from 'vitest';
import { buildLogQuery } from './logs';

describe('buildLogQuery', () => {
	it('omits empty filters', () => {
		const qs = buildLogQuery({ from: '', status: '', q: '', page: 1 });
		expect(qs).toBe('');
	});
	it('encodes all provided filters', () => {
		const qs = buildLogQuery({ from: '2026-12-01', status: '500', q: '/api/login admin', page: 3 });
		expect(qs).toBe('?from=2026-12-01&status=500&q=%2Fapi%2Flogin+admin&page=3');
	});
	it('drops page 1', () => {
		const qs = buildLogQuery({ from: '', status: '', q: '', page: 1 });
		expect(qs).not.toContain('page');
	});
});
