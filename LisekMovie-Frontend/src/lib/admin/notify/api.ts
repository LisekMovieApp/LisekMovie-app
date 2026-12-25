/**
 * Faza 52 — messages about events to Discord, Telegram, webhooks, ntfy,
 * Gotify and Slack: the panel's calls (`/api/admin/notify/*`) and the form of
 * a target. Addresses and tokens are typed once: the server never sends them
 * back, only a masked address.
 */
import { buildAuthHeader } from '$lib/auth';

export const SERVICES = ['discord', 'telegram', 'webhook', 'ntfy', 'gotify', 'slack'] as const;
export type Service = (typeof SERVICES)[number];

/** Types of events, in the order the form lists them. */
export const EVENT_TYPES = [
	'media.added',
	'media.reuploaded',
	'media.missing',
	'media.restored',
	'library.scan_completed',
	'warning.opened',
	'report.created',
	'game.record_broken',
	'game.achievement_rare',
	'game.daily_leader',
	'game.daily_perfect',
	'digest.weekly',
	'server.update_available',
	'server.health'
] as const;
export type EventType = (typeof EVENT_TYPES)[number];

/** Only for targets marked as administrative. */
export const administrative = (type: string) => type.startsWith('server.');

/** Variables of a template: the Polish name, the English one is on the server too. */
export const VARIABLES = {
	pl: ['tytuł', 'rok', 'sezon', 'odcinki', 'typ', 'biblioteka', 'opis', 'gatunki', 'ocena', 'autor', 'liczba', 'gra', 'poziom', 'wynik', 'poprzedni', 'gracz', 'poprzedni_gracz', 'wersja', 'nagłówek', 'adres'],
	en: ['title', 'year', 'season', 'episodes', 'type', 'library', 'overview', 'genres', 'rating', 'author', 'count', 'game', 'level', 'score', 'previous', 'player', 'previous_player', 'version', 'headline', 'link']
} as const;

export interface TargetOptions {
	chat_id?: string | null;
	thread_id?: number | null;
	api_base?: string | null;
	style?: 'embed' | 'text';
	poster?: boolean;
	emoji?: boolean;
	link?: boolean;
	silent?: boolean;
	priority?: number | null;
	body?: unknown;
}

export interface Target {
	id: string;
	name: string;
	service: Service;
	enabled: boolean;
	/** Masked. */
	address: string;
	has_token: boolean;
	has_signing_key: boolean;
	header_names: string[];
	options: TargetOptions;
	language: 'pl' | 'en';
	events: string[];
	administrative: boolean;
	libraries: string[] | null;
	max_age_rating: number | null;
	block_unrated: boolean;
	show_paths: boolean;
	window_seconds: number;
	list_over: number;
	digest_minute: number | null;
	templates: Record<string, string>;
	failures: number;
	paused_at: string | null;
	last_ok_at: string | null;
	last_error_at: string | null;
	last_error: string | null;
	created_at: string;
}

export interface TargetSecret {
	url?: string | null;
	token?: string | null;
	topic?: string | null;
	headers?: Record<string, string> | null;
}

export type TargetRequest = Omit<
	Target,
	'id' | 'address' | 'has_token' | 'has_signing_key' | 'header_names' | 'failures' | 'paused_at' | 'last_ok_at' | 'last_error_at' | 'last_error' | 'created_at'
> & { secret: TargetSecret; new_signing_key?: boolean };

export interface SavedTarget {
	target: Target;
	/** Shown once. */
	signing_key: string | null;
}

export interface TestResult {
	ok: boolean;
	status: number | null;
	error: string | null;
	duration_ms: number;
}

export interface Preview {
	first_line: string;
	text: string;
	fields: { label: string; value: string }[];
	color: string;
	variables: Record<string, string>;
}

export interface Delivery {
	id: string;
	target_id: string;
	target: string;
	event_id: number;
	event_type: string;
	title: string;
	status: 'waiting' | 'sending' | 'sent' | 'failed' | 'skipped';
	attempts: number;
	response_code: number | null;
	error: string | null;
	created_at: string;
	next_attempt_at: string;
	finished_at: string | null;
}

export interface IntegrationSettings {
	events: {
		window_seconds: number;
		details_wait_seconds: number;
		summary_over: number;
		skip_first_scan: boolean;
		retention_days: number;
		record_merge_seconds: number;
		record_cooldown_seconds: number;
		record_min_gain: number;
		record_min_score: number;
		announce_first_record: boolean;
		record_periods: string[];
		rare_percent: number;
	};
	messages: { allow_local: boolean; public_url: string | null; log_days: number; weekly_digest: boolean };
}

export interface Numbers {
	api_keys: number;
	targets: number;
	targets_active: number;
	targets_paused: number;
	waiting: number;
	sent_24h: number;
	failed_24h: number;
}

/** A refusal with the server's words (`message`, `message_pl`) and detail. */
export class NotifyError extends Error {
	constructor(
		public status: number,
		public code: string | null,
		public en: string | null = null,
		public pl: string | null = null,
		public detail: string | null = null
	) {
		super(code ?? `HTTP ${status}`);
	}

	/** In the language of the panel; `null`: use a general text. */
	text(locale: string): string | null {
		const words = locale === 'pl' ? this.pl : this.en;
		return words ? (this.detail ? `${words.replace(/\.$/, '')}: ${this.detail}` : words) : null;
	}
}

const BASE = '/api/admin/notify';

async function call<T>(token: string, path: string, method = 'GET', body?: unknown): Promise<T> {
	const response = await fetch(`${BASE}${path}`, {
		method,
		headers: { ...buildAuthHeader(token), ...(body === undefined ? {} : { 'Content-Type': 'application/json' }) },
		...(body === undefined ? {} : { body: JSON.stringify(body) })
	});
	if (!response.ok) {
		const said = (await response.json().catch(() => ({}))) as Record<string, unknown>;
		const text = (key: string) => (typeof said[key] === 'string' ? (said[key] as string) : null);
		throw new NotifyError(response.status, text('error_code'), text('message'), text('message_pl'), text('detail'));
	}
	return response.status === 204 ? (undefined as T) : ((await response.json()) as T);
}

const at = (id: string) => encodeURIComponent(id);

export const fetchTargets = (token: string) => call<Target[]>(token, '/targets');
export const saveTarget = (token: string, id: string | null, body: TargetRequest) =>
	call<SavedTarget>(token, id ? `/targets/${at(id)}` : '/targets', id ? 'PUT' : 'POST', body);
export const deleteTarget = (token: string, id: string) => call<void>(token, `/targets/${at(id)}`, 'DELETE');
export const testTarget = (token: string, id: string) => call<TestResult>(token, `/targets/${at(id)}/test`, 'POST');
export const resumeTarget = (token: string, id: string) => call<void>(token, `/targets/${at(id)}/resume`, 'POST');
export const fetchPreview = (token: string, body: { event: string; language: string; template?: string; emoji?: boolean; show_paths?: boolean }) =>
	call<Preview>(token, '/preview', 'POST', body);
export const fetchSettings = (token: string) => call<IntegrationSettings>(token, '/settings');
export const saveSettings = (token: string, s: IntegrationSettings) => call<IntegrationSettings>(token, '/settings', 'PUT', s);
export const fetchNumbers = (token: string) => call<Numbers>(token, '/numbers');
export const retryDelivery = (token: string, id: string) => call<void>(token, `/deliveries/${at(id)}/retry`, 'POST');
export const deleteDelivery = (token: string, id: string) => call<void>(token, `/deliveries/${at(id)}`, 'DELETE');

export function fetchDeliveries(token: string, q: { target?: string; status?: string; cursor?: string } = {}) {
	const params = new URLSearchParams();
	for (const [k, v] of Object.entries(q)) if (v) params.set(k, v);
	const query = params.toString();
	return call<{ deliveries: Delivery[]; next_cursor: string | null }>(token, `/deliveries${query ? `?${query}` : ''}`);
}

// --- The form -----------------------------------------------------------------

/** What the form holds; everything is text, as typed. */
export interface TargetForm {
	name: string;
	service: Service;
	enabled: boolean;
	url: string;
	token: string;
	topic: string;
	chatId: string;
	threadId: string;
	apiBase: string;
	headers: { name: string; value: string }[];
	body: string;
	style: 'embed' | 'text';
	poster: boolean;
	emoji: boolean;
	link: boolean;
	silent: boolean;
	priority: string;
	language: 'pl' | 'en';
	events: string[];
	administrative: boolean;
	libraries: string[] | null;
	maxAge: number | null;
	blockUnrated: boolean;
	showPaths: boolean;
	digest: boolean;
	/** "09:00" */
	digestTime: string;
	windowMinutes: number;
	listOver: number;
	templates: Record<string, string>;
	newSigningKey: boolean;
}

export function clockOf(minute: number): string {
	return `${String(Math.floor(minute / 60)).padStart(2, '0')}:${String(minute % 60).padStart(2, '0')}`;
}

export function minuteOf(clock: string): number | null {
	const m = /^(\d{1,2}):(\d{2})/.exec(clock);
	if (!m) return null;
	const minute = Number(m[1]) * 60 + Number(m[2]);
	return minute < 1440 && Number(m[2]) < 60 ? minute : null;
}

/** The form of a target, or of a new one. Secrets start empty: typing replaces them. */
export function formOf(target: Target | null, panelLanguage: string): TargetForm {
	const o = target?.options ?? {};
	return {
		name: target?.name ?? '',
		service: target?.service ?? 'discord',
		enabled: target?.enabled ?? true,
		url: '',
		token: '',
		topic: '',
		chatId: o.chat_id ?? '',
		threadId: o.thread_id ? String(o.thread_id) : '',
		apiBase: o.api_base ?? '',
		headers: (target?.header_names ?? []).map((name) => ({ name, value: '' })),
		body: o.body ? JSON.stringify(o.body, null, 2) : '',
		style: o.style ?? 'embed',
		poster: o.poster ?? true,
		emoji: o.emoji ?? false,
		link: o.link ?? false,
		silent: o.silent ?? false,
		priority: o.priority === null || o.priority === undefined ? '' : String(o.priority),
		language: target?.language ?? (panelLanguage === 'pl' ? 'pl' : 'en'),
		events: [...(target?.events ?? ['media.added', 'media.reuploaded'])],
		administrative: target?.administrative ?? false,
		libraries: target?.libraries ? [...target.libraries] : null,
		maxAge: target?.max_age_rating ?? null,
		blockUnrated: target?.block_unrated ?? true,
		showPaths: target?.show_paths ?? false,
		digest: target?.digest_minute !== null && target?.digest_minute !== undefined,
		digestTime: clockOf(target?.digest_minute ?? 540),
		windowMinutes: Math.round((target?.window_seconds ?? 0) / 60),
		listOver: target?.list_over ?? 10,
		templates: { ...(target?.templates ?? {}) },
		newSigningKey: false
	};
}

/** What is wrong with the form before it is sent (a translation key), or `null`. */
export function formProblem(f: TargetForm, existing: Target | null): string | null {
	const fresh = !existing || existing.service !== f.service;
	if (!f.name.trim()) return 'notify.problem.name';
	if (fresh && f.service !== 'telegram' && !f.url.trim()) return 'notify.problem.address';
	if (fresh && (f.service === 'telegram' || f.service === 'gotify') && !f.token.trim()) return 'notify.problem.token';
	if (f.service === 'telegram' && !f.chatId.trim()) return 'notify.problem.chat';
	if (fresh && f.service === 'ntfy' && !f.topic.trim()) return 'notify.problem.topic';
	if (f.events.length === 0) return 'notify.problem.events';
	if (f.service === 'webhook' && f.body.trim()) {
		try {
			JSON.parse(f.body);
		} catch {
			return 'notify.problem.body';
		}
	}
	if (f.digest && minuteOf(f.digestTime) === null) return 'notify.problem.time';
	return null;
}

/** An empty secret means "keep what is saved". */
const typed = (v: string) => (v.trim() ? v.trim() : null);

export function requestOf(f: TargetForm): TargetRequest {
	const service = f.service;
	const headers = Object.fromEntries(f.headers.filter((h) => h.name.trim()).map((h) => [h.name.trim(), h.value]));
	return {
		name: f.name.trim(),
		service,
		enabled: f.enabled,
		secret: {
			url: service === 'telegram' ? null : typed(f.url),
			token: service === 'telegram' || service === 'ntfy' || service === 'gotify' ? typed(f.token) : null,
			topic: service === 'ntfy' ? typed(f.topic) : null,
			headers: service === 'webhook' ? headers : null
		},
		options: {
			chat_id: service === 'telegram' ? f.chatId.trim() : null,
			thread_id: service === 'telegram' && /^\d+$/.test(f.threadId.trim()) ? Number(f.threadId) : null,
			api_base: service === 'telegram' ? typed(f.apiBase) : null,
			style: f.style,
			poster: f.poster,
			emoji: f.emoji,
			link: f.link,
			silent: f.silent,
			priority: (service === 'ntfy' || service === 'gotify') && /^\d+$/.test(f.priority.trim()) ? Number(f.priority) : null,
			body: service === 'webhook' && f.body.trim() ? JSON.parse(f.body) : null
		},
		language: f.language,
		events: f.events.filter((e) => f.administrative || !administrative(e)),
		administrative: f.administrative,
		libraries: f.libraries,
		max_age_rating: f.maxAge,
		block_unrated: f.blockUnrated,
		show_paths: f.showPaths,
		window_seconds: f.digest ? 0 : Math.max(0, Math.round(f.windowMinutes)) * 60,
		list_over: f.listOver,
		digest_minute: f.digest ? minuteOf(f.digestTime) : null,
		templates: Object.fromEntries(Object.entries(f.templates).filter(([, v]) => v.trim())),
		...(f.newSigningKey ? { new_signing_key: true } : {})
	};
}
