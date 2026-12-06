import { describe, expect, it } from 'vitest';
import {
	countryCode,
	countryFlag,
	countryLabel,
	deviceLabel,
	fmtCount,
	fmtMs,
	fmtPct,
	fmtShare,
	fmtTsShort,
	sparklinePoints
} from './format';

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

describe('fmtShare', () => {
	it('rounds a fraction to whole percent', () => {
		expect(fmtShare(0.42)).toBe('42%');
		expect(fmtShare(0.999)).toBe('100%');
		expect(fmtShare(0.004)).toBe('0%');
	});
	it('renders null as em dash', () => {
		expect(fmtShare(null)).toBe('—');
	});
});

describe('deviceLabel', () => {
	it('marks automated traffic as bot regardless of device', () => {
		expect(deviceLabel('desktop', true)).toBe('bot');
		expect(deviceLabel(null, true)).toBe('bot');
	});
	it('capitalises a known device', () => {
		expect(deviceLabel('mobile', false)).toBe('Mobile');
		expect(deviceLabel('desktop', false)).toBe('Desktop');
	});
	it('renders a missing device as em dash', () => {
		expect(deviceLabel(null, false)).toBe('—');
	});
});

describe('countryFlag', () => {
	it('derives the flag from a valid code', () => {
		expect(countryFlag('ID')).toBe('🇮🇩');
	});
	it('accepts lowercase input', () => {
		expect(countryFlag('de')).toBe('🇩🇪');
	});
	it('renders null as empty', () => {
		expect(countryFlag(null)).toBe('');
	});
	it('renders too-short or invalid codes as empty', () => {
		expect(countryFlag('')).toBe('');
		expect(countryFlag('USA')).toBe('');
		expect(countryFlag('1D')).toBe('');
	});
});

describe('countryLabel', () => {
	it('renders flag and upper-case code', () => {
		expect(countryLabel('id')).toBe('🇮🇩 ID');
	});
	it('renders null as em dash', () => {
		expect(countryLabel(null)).toBe('—');
		expect(countryLabel('USA')).toBe('—');
	});
});

describe('countryCode', () => {
	it('upper-cases a valid code', () => {
		expect(countryCode('id')).toBe('ID');
		expect(countryCode('DE')).toBe('DE');
	});
	it('falls back to em dash for missing or malformed codes', () => {
		expect(countryCode(null)).toBe('—');
		expect(countryCode('')).toBe('—');
		expect(countryCode('USA')).toBe('—');
		expect(countryCode('1D')).toBe('—');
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
