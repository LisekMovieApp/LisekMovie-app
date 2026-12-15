/**
 * Faza 35 — numbers and times on the statistics page, in the interface
 * language: "12 godz. 40 min", "1,2 tys.", "+12%", "3,4 GB".
 */
import { getLocale, t } from '$lib/i18n';

const INTL_LOCALES: Record<string, string> = { pl: 'pl-PL', en: 'en-GB' };

/** Intl locale for numbers and dates: the interface language (a new language's own code). */
export function intlLocale(): string {
	const l = getLocale();
	return INTL_LOCALES[l] ?? l;
}
const locale = intlLocale;

/** Time spent: "12 godz. 40 min", "40 min", "45 s", "3 dni 4 godz." for long totals. */
export function formatDuration(seconds: number | null | undefined): string {
	const total =
		Number.isFinite(seconds) && (seconds as number) > 0 ? Math.round(seconds as number) : 0;
	const days = Math.floor(total / 86400);
	const hours = Math.floor((total % 86400) / 3600);
	const minutes = Math.floor((total % 3600) / 60);
	if (days >= 3) return t('analytics.dur.dh', { d: formatNumber(days), h: hours });
	const allHours = Math.floor(total / 3600);
	if (allHours > 0)
		return minutes > 0
			? t('analytics.dur.hm', { h: allHours, m: minutes })
			: t('analytics.dur.h', { h: allHours });
	if (minutes > 0) return t('analytics.dur.m', { m: minutes });
	return t('analytics.dur.s', { s: total % 60 });
}

/** Hours with one decimal ("12,5 godz.") — chart axes. */
export function formatHours(seconds: number): string {
	const hours = seconds / 3600;
	return t('analytics.dur.hours', {
		h: new Intl.NumberFormat(locale(), { maximumFractionDigits: hours < 10 ? 1 : 0 }).format(hours)
	});
}

export function formatNumber(value: number | null | undefined, digits = 0): string {
	return new Intl.NumberFormat(locale(), { maximumFractionDigits: digits }).format(
		Number.isFinite(value) ? (value as number) : 0
	);
}

/** "1,2 tys.", "3,4 mln" (pl) / "1.2K" (en). */
export function formatCompact(value: number | null | undefined): string {
	return new Intl.NumberFormat(locale(), { notation: 'compact', maximumFractionDigits: 1 }).format(
		Number.isFinite(value) ? (value as number) : 0
	);
}

/** 0.42 → "42%". */
export function formatPercent(share: number | null | undefined, digits = 0): string {
	return new Intl.NumberFormat(locale(), {
		style: 'percent',
		maximumFractionDigits: digits
	}).format(Number.isFinite(share) ? (share as number) : 0);
}

export function formatBytes(bytes: number | null | undefined): string {
	const value = Number.isFinite(bytes) ? (bytes as number) : 0;
	const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
	let i = 0;
	let v = value;
	while (v >= 1024 && i < units.length - 1) {
		v /= 1024;
		i++;
	}
	return `${new Intl.NumberFormat(locale(), { maximumFractionDigits: v < 10 && i > 0 ? 1 : 0 }).format(v)} ${units[i]}`;
}

/** Change against the previous period: share (0.12 = +12 %), or null without a base. */
export function change(current: number, previous: number): number | null {
	if (!Number.isFinite(current) || !Number.isFinite(previous) || previous <= 0) return null;
	return (current - previous) / previous;
}

/** "+12%", "−8%", "0%". */
export function formatChange(share: number): string {
	const pct = Math.round(share * 100);
	if (pct === 0) return '0%';
	return `${pct > 0 ? '+' : '−'}${new Intl.NumberFormat(locale()).format(Math.abs(pct))}%`;
}

/** Local date of an API bucket (`2026-03-30T00:00:00`) for the axis. */
export function bucketLabel(bucket: string, granularity: string): string {
	const date = new Date(bucket.length === 10 ? `${bucket}T00:00:00` : bucket);
	if (Number.isNaN(date.getTime())) return bucket;
	const options: Intl.DateTimeFormatOptions =
		granularity === 'hour'
			? { hour: '2-digit', minute: '2-digit', day: 'numeric', month: 'numeric' }
			: granularity === 'month'
				? { month: 'short', year: 'numeric' }
				: { day: 'numeric', month: 'short' };
	return new Intl.DateTimeFormat(locale(), options).format(date);
}

export function formatDateTime(iso: string | null | undefined): string {
	if (!iso) return '–';
	const date = new Date(iso);
	return Number.isNaN(date.getTime())
		? '–'
		: new Intl.DateTimeFormat(locale(), { dateStyle: 'medium', timeStyle: 'short' }).format(date);
}

export function formatDate(iso: string | null | undefined): string {
	if (!iso) return '–';
	const date = new Date(iso.length === 10 ? `${iso}T00:00:00` : iso);
	return Number.isNaN(date.getTime())
		? '–'
		: new Intl.DateTimeFormat(locale(), { dateStyle: 'medium' }).format(date);
}

/** Nice round axis maximum and ticks for a value range. */
export function niceTicks(max: number, count = 4): number[] {
	if (!(max > 0)) return [0];
	const raw = max / count;
	const magnitude = 10 ** Math.floor(Math.log10(raw));
	const step = [1, 2, 2.5, 5, 10].map((m) => m * magnitude).find((s) => s >= raw) ?? raw;
	const ticks: number[] = [];
	for (let v = 0; v <= max + step * 0.001; v += step) ticks.push(Math.round(v * 1e6) / 1e6);
	if (ticks[ticks.length - 1] < max) ticks.push(ticks[ticks.length - 1] + step);
	return ticks;
}
