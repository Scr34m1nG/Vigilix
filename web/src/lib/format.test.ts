import { describe, expect, it } from 'vitest';
import { fmtCount, fmtMs, fmtPct, fmtTsShort, sparklinePoints } from './format';

describe('fmtMs', () => {
	it('renders null as em dash', () => {
		expect(fmtMs(null)).toBe('—');
	});
	it('renders milliseconds under 10s', () => {
		expect(fmtMs(142.6)).toBe('143 ms');
	});
	it('renders seconds at 10s and above', () => {
		expect(fmtMs(12_345)).toBe('12.3 s');
	});
});

describe('fmtPct', () => {
	it('renders null as em dash', () => {
		expect(fmtPct(null)).toBe('—');
	});
	it('keeps two decimals below 99.95', () => {
		expect(fmtPct(99.234)).toBe('99.23%');
	});
	it('rounds near-perfect uptime to integer', () => {
		expect(fmtPct(99.98)).toBe('100%');
	});
});

describe('fmtCount', () => {
	it('passes small numbers through', () => {
		expect(fmtCount(42)).toBe('42');
	});
	it('abbreviates thousands and millions', () => {
		expect(fmtCount(4210)).toBe('4.2k');
		expect(fmtCount(2_400_000)).toBe('2.4M');
	});
});

describe('fmtTsShort', () => {
	it('renders a compact zero-padded month-day and time', () => {
		expect(fmtTsShort(new Date(2026, 0, 5, 9, 7).getTime() / 1000)).toBe('01-05 09:07');
	});
	it('stays compact at the end of a month', () => {
		expect(fmtTsShort(new Date(2026, 11, 31, 23, 59).getTime() / 1000)).toBe('12-31 23:59');
	});
});

describe('sparklinePoints', () => {
	it('returns empty string for no data', () => {
		expect(sparklinePoints([], 100, 30)).toBe('');
	});
	it('flattens single value to the baseline', () => {
		expect(sparklinePoints([5], 100, 30)).toBe('2,28');
	});
	it('maps min to bottom and max to top', () => {
		const points = sparklinePoints([0, 10], 100, 30).split(' ');
		const [x0, y0] = points[0].split(',').map(Number);
		const [x1, y1] = points[1].split(',').map(Number);
		expect(y0).toBeCloseTo(28);
		expect(y1).toBeCloseTo(2);
		expect(x1).toBeGreaterThan(x0);
	});
	it('centers flat series on the baseline', () => {
		const [x, y] = sparklinePoints([7, 7, 7], 100, 30).split(' ')[0].split(',').map(Number);
		expect(y).toBeCloseTo(28);
		expect(x).toBeCloseTo(2);
	});
});
